//! El parpadeo del cursor.

use std::time::Duration;

use gpui::{Context, Task};
use gpui_component::input::CursorBlink;

use crate::TerminalView;

/// En qué momento del parpadeo está el cursor.
///
/// Solo hay un reloj en marcha mientras parpadea. Con el cursor fijo, sin el foco o ya
/// parado no queda ninguno, y soltar la vista suelta el que haya.
#[derive(Default)]
pub(crate) struct Blink {
    /// Lo que se sigue, si el cursor parpadea.
    policy: Option<CursorBlink>,
    /// Cuánto lleva sin moverse.
    idle: Duration,
    /// Está en la fase en la que no se ve.
    hidden: bool,
    clock: Option<Task<()>>,
}

impl Blink {
    pub fn is_hidden(&self) -> bool {
        self.hidden
    }

    /// Si queda algo por parpadear.
    #[cfg(test)]
    pub fn is_ticking(&self) -> bool {
        self.clock.is_some()
    }

    /// Empieza a parpadear, a la vista, o se queda fijo con `None`. Si ya estaba así no
    /// cambia nada, salvo que `moved` diga que el cursor se acaba de mover: entonces
    /// vuelve a empezar.
    ///
    /// Devuelve si ha cambiado lo que se ve.
    pub fn follow(
        &mut self,
        policy: Option<CursorBlink>,
        moved: bool,
        cx: &mut Context<TerminalView>,
    ) -> bool {
        if policy == self.policy && !(moved && policy.is_some()) {
            return false;
        }
        let was_hidden = self.hidden;
        *self = Self {
            policy,
            ..Self::default()
        };
        self.wait(cx);
        was_hidden
    }

    /// Pone el reloj hasta el siguiente cambio, si queda alguno.
    fn wait(&mut self, cx: &mut Context<TerminalView>) {
        self.clock = None;
        let Some(policy) = self.policy else {
            return;
        };
        let left = policy
            .idle_timeout()
            .map(|timeout| timeout.saturating_sub(self.idle));
        let Some(phase) = policy
            .interval()
            .map(|interval| left.map_or(interval, |left| left.min(interval)))
            .filter(|phase| !phase.is_zero())
        else {
            return;
        };
        self.clock = Some(cx.spawn(async move |view, cx| {
            cx.background_executor().timer(phase).await;
            // Si la vista ya no está, no hay nada que hacer.
            let _ = view.update(cx, |view, cx| {
                if view.blink.turn(phase, cx) {
                    cx.notify();
                }
            });
        }));
    }

    /// Ha pasado una fase. Devuelve si ha cambiado lo que se ve.
    fn turn(&mut self, phase: Duration, cx: &mut Context<TerminalView>) -> bool {
        self.idle += phase;
        let stops = self
            .policy
            .and_then(|policy| policy.idle_timeout())
            .is_some_and(|timeout| self.idle >= timeout);
        // Se para a la vista.
        let hidden = !self.hidden && !stops;
        let changed = hidden != self.hidden;
        self.hidden = hidden;
        self.wait(cx);
        changed
    }
}
