//! Abrir una ventana.

use gpui::{App, Entity, Render, Task, Window, WindowHandle, WindowOptions};

/// Abre una ventana con lo que haga `build`.
///
/// **Al volver puede no estar todavía**, y si se suelta la tarea antes de que acabe no se abre: hay
/// que esperarla, o dejarla suelta con `detach`.
pub fn open_window<V: Render + 'static>(
    options: WindowOptions,
    build: impl FnOnce(&mut Window, &mut App) -> Entity<V> + 'static,
    cx: &mut App,
) -> Task<gpui::Result<WindowHandle<V>>> {
    cx.open_window(options, build)
}
