//! Dueños de los objetos que crea libghostty-vt.
//!
//! Cada tipo guarda un manejador y lo libera al soltarse. Así, si la
//! construcción del backend falla a medias, lo que ya se creó se libera solo:
//! el constructor del prototipo S3 dejaba sin liberar la terminal y el
//! `Sink` si fallaba una de las creaciones siguientes.

use std::ptr;

use crate::check::check;
use crate::ffi;

/// Define un dueño para un manejador que se crea con
/// `ghostty_*_new(asignador, &mut manejador)` y se libera con
/// `ghostty_*_free(manejador)`.
macro_rules! owned_handle {
    ($(#[$doc:meta])* $name:ident, $raw:ty, $new:ident, $free:ident, $what:literal) => {
        $(#[$doc])*
        pub(crate) struct $name($raw);

        impl $name {
            pub(crate) fn new() -> tg_vt::Result<Self> {
                let mut raw: $raw = ptr::null_mut();
                // SAFETY: el asignador nulo pide el de la biblioteca y `raw` es
                // un puntero de salida válido durante la llamada.
                let code = unsafe { ffi::$new(ptr::null(), &mut raw) };
                check(code, concat!("crear ", $what))?;
                if raw.is_null() {
                    return Err(tg_vt::Error::new(
                        concat!("crear ", $what),
                        "la biblioteca devolvió un manejador nulo",
                    ));
                }
                Ok(Self(raw))
            }

            pub(crate) fn raw(&self) -> $raw {
                self.0
            }
        }

        impl Drop for $name {
            fn drop(&mut self) {
                // SAFETY: el manejador lo creó `new` y solo se libera aquí, una
                // vez.
                unsafe { ffi::$free(self.0) };
            }
        }
    };
}

owned_handle!(
    /// Un estado de render: la copia de la pantalla de la que se leen las
    /// filas de cada fotograma.
    RenderStateHandle,
    ffi::RenderState,
    ghostty_render_state_new,
    ghostty_render_state_free,
    "el estado de render"
);

owned_handle!(
    /// El iterador de filas de un estado de render.
    RowIteratorHandle,
    ffi::RowIterator,
    ghostty_render_state_row_iterator_new,
    ghostty_render_state_row_iterator_free,
    "el iterador de filas"
);

owned_handle!(
    /// El iterador de celdas de una fila.
    RowCellsHandle,
    ffi::RowCells,
    ghostty_render_state_row_cells_new,
    ghostty_render_state_row_cells_free,
    "el iterador de celdas"
);

owned_handle!(
    /// El codificador de teclas.
    KeyEncoderHandle,
    ffi::KeyEncoder,
    ghostty_key_encoder_new,
    ghostty_key_encoder_free,
    "el codificador de teclas"
);

owned_handle!(
    /// Un evento de tecla para el codificador.
    KeyEventHandle,
    ffi::KeyEvent,
    ghostty_key_event_new,
    ghostty_key_event_free,
    "un evento de tecla"
);

owned_handle!(
    /// El codificador del ratón.
    MouseEncoderHandle,
    ffi::MouseEncoder,
    ghostty_mouse_encoder_new,
    ghostty_mouse_encoder_free,
    "el codificador del ratón"
);

owned_handle!(
    /// Un evento de ratón para el codificador.
    MouseEventHandle,
    ffi::MouseEvent,
    ghostty_mouse_event_new,
    ghostty_mouse_event_free,
    "un evento de ratón"
);

/// La terminal.
pub(crate) struct TerminalHandle(ffi::Terminal);

impl TerminalHandle {
    pub(crate) fn new(cols: u16, rows: u16) -> tg_vt::Result<Self> {
        let mut raw: ffi::Terminal = ptr::null_mut();
        // SAFETY: el asignador nulo pide el de la biblioteca y `raw` es un
        // puntero de salida válido durante la llamada. `GridSize` garantiza
        // que las dos medidas pasan de 0.
        let code = unsafe { ffi::ghostty_terminal_new(ptr::null(), &mut raw, cols, rows) };
        check(code, "crear la terminal")?;
        if raw.is_null() {
            return Err(tg_vt::Error::new(
                "crear la terminal",
                "la biblioteca devolvió un manejador nulo",
            ));
        }
        Ok(Self(raw))
    }

    pub(crate) fn raw(&self) -> ffi::Terminal {
        self.0
    }
}

impl Drop for TerminalHandle {
    fn drop(&mut self) {
        // SAFETY: la terminal la creó `new` y solo se libera aquí, una vez.
        unsafe { ffi::ghostty_terminal_free(self.0) };
    }
}

/// Un formateador de la pantalla activa de una terminal. No puede vivir más
/// que la terminal: se crea y se suelta dentro de la misma llamada.
pub(crate) struct FormatterHandle(ffi::Formatter);

impl FormatterHandle {
    pub(crate) fn new(terminal: &TerminalHandle) -> tg_vt::Result<Self> {
        let mut raw: ffi::Formatter = ptr::null_mut();
        // SAFETY: la terminal está viva mientras dure el préstamo; `raw` es un
        // puntero de salida válido.
        let code =
            unsafe { ffi::ghostty_formatter_terminal_new(ptr::null(), &mut raw, terminal.raw()) };
        check(code, "crear el formateador")?;
        if raw.is_null() {
            return Err(tg_vt::Error::new(
                "crear el formateador",
                "la biblioteca devolvió un manejador nulo",
            ));
        }
        Ok(Self(raw))
    }

    pub(crate) fn raw(&self) -> ffi::Formatter {
        self.0
    }
}

impl Drop for FormatterHandle {
    fn drop(&mut self) {
        // SAFETY: el formateador lo creó `new` y solo se libera aquí, una vez.
        unsafe { ffi::ghostty_formatter_free(self.0) };
    }
}

/// Una referencia a una celda que sigue a su fila al desplazarse, podarse o
/// reajustarse la pantalla (`grid_ref_tracked.h`).
pub(crate) struct TrackedRef(ffi::TrackedGridRef);

impl TrackedRef {
    /// Una referencia a `point` de la pantalla activa de `terminal`.
    pub(crate) fn new(terminal: &TerminalHandle, point: ffi::Point) -> tg_vt::Result<Self> {
        let mut raw: ffi::TrackedGridRef = ptr::null_mut();
        // SAFETY: la terminal está viva; `raw` es un puntero de salida válido.
        let code = unsafe { ffi::ghostty_terminal_grid_ref_track(terminal.raw(), point, &mut raw) };
        check(code, "crear una referencia con seguimiento")?;
        if raw.is_null() {
            return Err(tg_vt::Error::new(
                "crear una referencia con seguimiento",
                "la biblioteca devolvió un manejador nulo",
            ));
        }
        Ok(Self(raw))
    }

    /// La posición de la celda en el sistema `tag`. `None` si la fila se
    /// soltó o si no cabe en ese sistema.
    pub(crate) fn point(&self, tag: i32) -> tg_vt::Result<Option<ffi::PointCoordinate>> {
        let mut out = ffi::PointCoordinate::default();
        // SAFETY: la referencia es válida hasta `drop`, aunque se haya soltado
        // su fila; `out` es un puntero de salida válido.
        let code = unsafe { ffi::ghostty_tracked_grid_ref_point(self.0, tag, &mut out) };
        Ok(crate::check::check_value(code, "leer una referencia con seguimiento")?.then_some(out))
    }

    /// Vuelve a anclar la referencia en `point` de la pantalla activa.
    pub(crate) fn set(&self, terminal: &TerminalHandle, point: ffi::Point) -> tg_vt::Result<()> {
        // SAFETY: la referencia y la terminal están vivas.
        let code = unsafe { ffi::ghostty_tracked_grid_ref_set(self.0, terminal.raw(), point) };
        check(code, "anclar una referencia con seguimiento")
    }
}

impl Drop for TrackedRef {
    fn drop(&mut self) {
        // SAFETY: la referencia la creó `new` y solo se libera aquí, una vez;
        // la cabecera dice que sigue siendo válida aunque la terminal ya no
        // exista.
        unsafe { ffi::ghostty_tracked_grid_ref_free(self.0) };
    }
}
