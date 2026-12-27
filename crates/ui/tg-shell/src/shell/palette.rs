//! La paleta abierta: qué enseña, y de quién es el foco mientras tanto.
//!
//! Mientras está abierta, el teclado es suyo, pero el panel que lo tenía sigue contando como
//! el que tiene el foco ([`Shell::focused`]): desde él se hace lo que se elija, y a él
//! vuelve. Si se cierra solo, lo hereda otro, como siempre.

use gpui::{
    Action, App, AppContext as _, Context, Entity, FocusHandle, Focusable as _, KeyDownEvent,
    KeyUpEvent, OperatingSystem, Window,
};
use tg_terminal_view::actions::{Copy, Paste};
use tg_types::{PanelKind, PanelSpec, Surface};

use super::Shell;
use super::leaving::Gone;
use crate::actions::{ACTIONS, Entry, PALETTE};
use crate::palette::Palette;
use crate::tree::{self, Place, Side};

/// La paleta, y a dónde vuelve el foco.
pub(super) struct Open {
    pub(super) view: Entity<Palette>,
    /// El panel desde el que se hace lo que se elija, y que tendrá el foco al cerrarla.
    pub(super) from: PanelSpec,
    /// Lo que tenía el foco: puede ser algo de dentro de ese panel.
    back: Option<FocusHandle>,
}

impl Open {
    /// Ahora le toca a otro panel.
    pub(super) fn now_from(&mut self, panel: PanelSpec) {
        self.from = panel;
        self.back = None;
    }
}

impl Shell {
    /// La abre, o la cierra. Sin ninguna disposición todavía, no hay qué enseñar.
    pub(crate) fn toggle_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.palette.is_some() {
            return self.close_palette(None, window, cx);
        }
        let Some(from) = self.here(window, cx) else {
            return;
        };
        // Lo que se estuviera arrastrando se queda debajo, donde no se puede soltar.
        cx.stop_active_drag(window);
        let back = window.focused(cx);
        let shell = cx.entity();
        let view = cx.new(|cx| Palette::new(&shell, window, cx));
        view.focus_handle(cx).focus(window, cx);
        self.palette = Some(Open { view, from, back });
        cx.notify();
    }

    /// La cierra, si está abierta, y devuelve el foco a donde estaba. `key` es la tecla con la
    /// que se ha hecho: mientras siga apretada, no es para nadie.
    pub(crate) fn close_palette(
        &mut self,
        key: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Antes de quitarla: después, el foco no está en ningún panel.
        let here = self.here(window, cx);
        let Some(Open { view, back, .. }) = self.palette.take() else {
            return;
        };
        if let Some(key) = key {
            self.held_key = Some(key.to_owned());
        }
        if let Some(handle) = here.and_then(|here| self.panels.get(here)) {
            // Mientras estaba abierta, el panel puede haber cambiado por dentro: un terminal
            // que se ha vuelto a abrir, o que ahora ya tiene vista.
            let same = back.filter(|back| back.is_rendered(window) && back != handle.outer());
            let back = same.unwrap_or_else(|| handle.target(cx));
            back.focus(window, cx);
        }
        self.leave(Gone::Palette(view), cx);
        cx.notify();
    }

    /// Se ha elegido `entry` en la paleta: se cierra y se hace, desde el panel de antes.
    pub(crate) fn choose(
        &mut self,
        entry: &'static Entry,
        key: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_palette(key, window, cx);
        (entry.run)(self, window, cx);
    }

    /// Lo que se puede hacer ahora desde el panel que tenía el foco, sin la propia paleta, y
    /// quién lo tendría si ella no estuviera: por él se sabe qué atajos valen. `None` si no
    /// está abierta.
    ///
    /// Lo que no se puede no sale, en vez de salir apagado: cada fila hace algo, y con las
    /// flechas no se pasa por ninguna que no. Al buscar una de las que faltan, la paleta dice
    /// que puede ser por eso.
    pub(crate) fn offered(&self, cx: &App) -> Option<(Vec<&'static Entry>, FocusHandle)> {
        let from = self.palette.as_ref()?.from;
        let offered = ACTIONS.iter().filter(|entry| entry.name != PALETTE);
        let offered = offered.filter(|entry| (entry.can)(self, from, cx));
        let target = self.panels.get(from)?.target(cx);
        Some((offered.collect(), target))
    }

    /// Si es una repetición de la tecla que abrió o cerró la paleta, que no se ha soltado
    /// todavía. Con cualquier otra tecla deja de contar.
    pub(crate) fn is_held_still(&mut self, event: &KeyDownEvent, cx: &App) -> bool {
        // En X11 GPUI no dice nunca que una tecla se repite; en los demás sistemas, sí.
        let os = cx.platform_info().os;
        let is_unsure = matches!(os, OperatingSystem::Linux | OperatingSystem::FreeBsd);
        let is_same = self.held_key.as_ref() == Some(&event.keystroke.key);
        let is_held = is_same && (event.is_held || is_unsure);
        if !is_held {
            self.held_key = None;
        }
        is_held
    }

    pub(super) fn on_key_up(&mut self, event: &KeyUpEvent, _: &mut Window, _: &mut Context<Self>) {
        if self.held_key.as_ref() == Some(&event.keystroke.key) {
            self.held_key = None;
        }
    }

    // Lo que se puede hacer ahora desde un panel, para la lista de acciones.

    pub(crate) fn can_open(&self, place: Place, here: PanelSpec) -> bool {
        let new = PanelSpec::new(self.layouts.free_id(), PanelKind::Terminal);
        let current = self.layouts.current();
        current.is_some_and(|spec| tree::with(spec, new, here, place).is_ok())
    }

    pub(crate) fn tab_beside(&self, here: PanelSpec, forward: bool) -> Option<PanelSpec> {
        tree::turn(self.layouts.current()?, here, forward)
    }

    pub(crate) fn panel_beside(&self, here: PanelSpec, side: Side) -> Option<PanelSpec> {
        tree::neighbor(self.layouts.current()?, here, side)
    }

    /// Si se vería otra cosa, o el foco pasaría a otro panel.
    pub(crate) fn can_show(&self, surface: Surface, here: PanelSpec) -> bool {
        let current = self.layouts.current();
        let front = current.and_then(|spec| tree::front(spec, surface));
        surface != self.surface() || front != Some(here)
    }

    pub(crate) fn can_reset(&self, here: PanelSpec) -> bool {
        self.layouts.can_reset(Some(here))
    }

    /// Si hay algo seleccionado que se pueda leer.
    pub(crate) fn can_copy(&self, here: PanelSpec, cx: &App) -> bool {
        let terminal = self.panels.get(here).and_then(|handle| handle.terminal());
        terminal.is_some_and(|terminal| terminal.read(cx).can_copy(cx))
    }

    pub(crate) fn can_paste(&self, here: PanelSpec, cx: &App) -> bool {
        let terminal = self.panels.get(here).and_then(|handle| handle.terminal());
        terminal.is_some_and(|terminal| terminal.read(cx).is_running())
    }

    // Lo que hace la vista de un panel cuando se pide sin su tecla.

    pub(crate) fn copy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ask_view(&Copy, window, cx);
    }

    pub(crate) fn paste(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ask_view(&Paste, window, cx);
    }

    fn ask_view(&self, action: &dyn Action, window: &mut Window, cx: &mut Context<Self>) {
        let here = self.here(window, cx);
        let Some(handle) = here.and_then(|here| self.panels.get(here)) else {
            return;
        };
        let (view, action) = (handle.target(cx), action.boxed_clone());
        // Le llega también a esta vista, así que no puede ser mientras se está cambiando.
        window.defer(cx, move |window, cx| {
            view.dispatch_action(&*action, window, cx);
        });
    }
}

#[cfg(test)]
impl Shell {
    pub(crate) fn open_palette(&self) -> Option<Entity<Palette>> {
        self.palette.as_ref().map(|open| open.view.clone())
    }
}
