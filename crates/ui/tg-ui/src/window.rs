//! Abrir una ventana.

use gpui::{App, Entity, Render, Task, Window, WindowHandle, WindowOptions};

/// Abre una ventana con lo que haga `build`.
///
/// **Al volver puede no estar todavía**, y si se suelta la tarea antes de que acabe no se abre: hay
/// que esperarla, o dejarla suelta con `detach`. Es como lo hace GPUI desde la 0.3.0; con la
/// versión fijada la ventana está ya abierta al volver.
pub fn open_window<V: Render + 'static>(
    options: WindowOptions,
    build: impl FnOnce(&mut Window, &mut App) -> Entity<V> + 'static,
    cx: &mut App,
) -> Task<gpui::Result<WindowHandle<V>>> {
    Task::ready(cx.open_window(options, build))
}
