//! Lo que los callbacks de libghostty-vt dejan para el backend, y los propios
//! callbacks.
//!
//! La biblioteca llama a los callbacks de forma síncrona, dentro de
//! `ghostty_terminal_vt_write` y de `ghostty_terminal_resize`, en el mismo
//! hilo. Cada uno recibe el puntero que se registró con
//! `GHOSTTY_TERMINAL_OPT_USERDATA`: un [`Sink`] que el backend crea con
//! `Box::into_raw` y no libera hasta después de liberar la terminal, así que
//! el puntero vale mientras la terminal viva.
//!
//! Ningún pánico cruza la frontera con C: cada callback corre su cuerpo
//! dentro de `catch_unwind` ([`with_sink`]). Si uno entra en pánico, o si
//! una lectura que hace de la terminal devuelve un código de error, el
//! `Sink` guarda el fallo, el callback devuelve un valor neutro y la
//! siguiente llamada del backend devuelve el error, y todas las que siguen.
//!
//! Los callbacks vienen de `spikes/s3-vt/src/ghostty/mod.rs:44-282`, del
//! prototipo S3, con estos cambios: el de secuencias desconocidas mira la
//! etiqueta antes de leer la unión; todos llevan `catch_unwind`; los de
//! tamaño y tema contestan con lo que les dice el backend; y hay dos nuevos,
//! el de reinicio y el de tema.

use std::any::Any;
use std::ffi::c_void;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr;

use tg_vt::{ProgramState, ProgramStatus, PromptMark, StatusKind, TermEvent};

use crate::check::check_value;
use crate::ffi;

/// Una marca de prompt (OSC 133) con lo necesario para numerar su línea
/// cuando la numeración esté al día, al acabar el trozo de `feed` en el que
/// llegó.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PromptAt {
    pub(crate) mark: PromptMark,
    /// La fila del cursor en la pantalla activa.
    pub(crate) cursor_y: u16,
    /// Las filas de historial de la pantalla activa al llegar la marca.
    pub(crate) scrollback: u64,
    /// Si llegó con la pantalla alternativa activa.
    pub(crate) alternate: bool,
}

/// Un evento a medio hacer: los de prompt esperan a que se sepa su línea.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Pending {
    Event(TermEvent),
    Prompt(PromptAt),
}

/// Lo que dejan los callbacks.
#[derive(Debug)]
pub(crate) struct Sink {
    /// Lo que la biblioteca escribe al programa: las respuestas.
    pub(crate) replies: Vec<u8>,
    /// Los eventos, en orden.
    pub(crate) events: Vec<Pending>,
    /// Lo que dijo el callback de la retención de la salida sincronizada,
    /// en orden: `true` al abrirse y `false` al cerrarse.
    pub(crate) holds: Vec<bool>,
    /// El último título que se avisó, para avisar de que se quitó al
    /// reiniciar.
    pub(crate) title: String,
    /// El tema que se contesta a `CSI ? 996 n` (`GhosttyColorScheme`).
    pub(crate) scheme: i32,
    /// El tamaño de la celda en píxeles que dio el último `resize`. `None`
    /// antes del primero: entonces no se contesta a las consultas de tamaño.
    pub(crate) cell_px: Option<(u32, u32)>,
    /// El primer fallo de un callback, si hubo uno: un pánico o un código
    /// de error de una lectura de la terminal.
    pub(crate) failure: Option<String>,
    /// Las secuencias desconocidas que llegaron, con su etiqueta y su
    /// contenido. Solo en los tests, que miden qué entrega la biblioteca.
    #[cfg(test)]
    pub(crate) unknown: Vec<(i32, Vec<u8>)>,
    /// Si es `true`, el callback de la campana entra en pánico. Solo en los
    /// tests, para comprobar que el pánico no cruza a C.
    #[cfg(test)]
    pub(crate) panic_on_bell: bool,
    /// Si es `true`, las lecturas de la terminal que hacen los callbacks
    /// piden un dato que no existe, y la biblioteca contesta con un error.
    /// Solo en los tests, para comprobar que el error no se pierde.
    #[cfg(test)]
    pub(crate) break_reads: bool,
}

impl Sink {
    pub(crate) fn new() -> Self {
        Self {
            replies: Vec::new(),
            events: Vec::new(),
            holds: Vec::new(),
            title: String::new(),
            scheme: ffi::COLOR_SCHEME_DARK,
            cell_px: None,
            failure: None,
            #[cfg(test)]
            unknown: Vec::new(),
            #[cfg(test)]
            panic_on_bell: false,
            #[cfg(test)]
            break_reads: false,
        }
    }

    /// Apunta el fallo de un callback, si es el primero.
    fn record_failure(&mut self, message: String) {
        if self.failure.is_none() {
            self.failure = Some(message);
        }
    }

    /// Apunta el error de una lectura hecha dentro de un callback.
    fn record_error(&mut self, error: &tg_vt::Error) {
        self.record_failure(format!(
            "un callback de libghostty-vt no pudo {}: {}",
            error.operation(),
            error.detail()
        ));
    }

    /// El dato `data` de la terminal que lee un callback. En los tests, con
    /// [`Sink::break_reads`], uno que no existe.
    fn data(&self, data: i32) -> i32 {
        #[cfg(test)]
        if self.break_reads {
            return ffi::DATA_INVALID;
        }
        data
    }
}

/// Corre `body` con el `Sink` de `userdata`, sin dejar que un pánico cruce a
/// C. Si `userdata` es nulo o `body` entra en pánico, devuelve `fallback`.
fn with_sink<R>(userdata: *mut c_void, fallback: R, body: impl FnOnce(&mut Sink) -> R) -> R {
    if userdata.is_null() {
        return fallback;
    }
    let result = catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: `userdata` es el `Sink` que el backend registró con
        // `GHOSTTY_TERMINAL_OPT_USERDATA`, creado con `Box::into_raw` y
        // liberado solo después de la terminal. Los callbacks corren en el
        // hilo del backend, dentro de una llamada a la biblioteca durante la
        // que el backend no tiene ninguna referencia al `Sink`.
        let sink = unsafe { &mut *userdata.cast::<Sink>() };
        body(sink)
    }));
    match result {
        Ok(value) => value,
        Err(payload) => {
            let message = panic_message(payload.as_ref());
            // SAFETY: como arriba; la referencia de dentro de `catch_unwind`
            // ya no existe.
            let sink = unsafe { &mut *userdata.cast::<Sink>() };
            sink.record_failure(format!(
                "un callback de libghostty-vt entró en pánico: {message}"
            ));
            fallback
        }
    }
}

fn panic_message(payload: &(dyn Any + Send)) -> String {
    if let Some(text) = payload.downcast_ref::<&str>() {
        (*text).to_owned()
    } else if let Some(text) = payload.downcast_ref::<String>() {
        text.clone()
    } else {
        "un pánico sin mensaje".to_owned()
    }
}

/// Copia una cadena prestada por la biblioteca.
///
/// # Safety
///
/// `text` tiene que venir de la biblioteca y seguir siendo válida: `len`
/// bytes legibles en `ptr`.
pub(crate) unsafe fn copy_string(text: ffi::GString) -> String {
    // SAFETY: lo garantiza quien llama.
    String::from_utf8_lossy(&unsafe { copy_bytes(text) }).into_owned()
}

/// Copia unos bytes prestados por la biblioteca.
///
/// # Safety
///
/// Como [`copy_string`].
pub(crate) unsafe fn copy_bytes(text: ffi::GString) -> Vec<u8> {
    if text.ptr.is_null() || text.len == 0 {
        return Vec::new();
    }
    // SAFETY: la biblioteca garantiza `len` bytes legibles en `ptr` mientras
    // dure el callback o hasta la siguiente llamada que cambie la terminal.
    unsafe { std::slice::from_raw_parts(text.ptr, text.len) }.to_vec()
}

/// Lee un dato de la terminal de tipo `T`, para la operación `operation`.
/// `Ok(None)` si la biblioteca contesta que no hay valor
/// (`GHOSTTY_NO_VALUE`); cualquier otro código que no sea de éxito es un
/// error.
///
/// # Safety
///
/// `terminal` tiene que ser una terminal viva y `T` el tipo que la cabecera
/// documenta para `data`.
pub(crate) unsafe fn terminal_get<T: Default>(
    terminal: ffi::Terminal,
    data: i32,
    operation: &str,
) -> tg_vt::Result<Option<T>> {
    let mut out = T::default();
    // SAFETY: lo garantiza quien llama.
    let code = unsafe { ffi::ghostty_terminal_get(terminal, data, ptr::from_mut(&mut out).cast()) };
    Ok(check_value(code, operation)?.then_some(out))
}

/// Lee una cadena de la terminal (título o directorio), para la operación
/// `operation`. Sin valor, la cadena vacía; con un código de error, el
/// error.
///
/// # Safety
///
/// `terminal` tiene que ser una terminal viva y `data` un dato de tipo
/// `GhosttyString`.
pub(crate) unsafe fn terminal_string(
    terminal: ffi::Terminal,
    data: i32,
    operation: &str,
) -> tg_vt::Result<String> {
    let mut text = ffi::GString {
        ptr: ptr::null(),
        len: 0,
    };
    // SAFETY: lo garantiza quien llama; la cadena prestada se copia antes de
    // cualquier otra llamada.
    unsafe {
        let code = ffi::ghostty_terminal_get(terminal, data, ptr::from_mut(&mut text).cast());
        if !check_value(code, operation)? {
            return Ok(String::new());
        }
        Ok(copy_string(text))
    }
}

pub(crate) extern "C" fn on_write_pty(
    _: ffi::Terminal,
    userdata: *mut c_void,
    data: *const u8,
    len: usize,
) {
    with_sink(userdata, (), |sink| {
        if data.is_null() || len == 0 {
            return;
        }
        // SAFETY: `data` vale `len` bytes mientras dura el callback.
        let bytes = unsafe { std::slice::from_raw_parts(data, len) };
        sink.replies.extend_from_slice(bytes);
    });
}

pub(crate) extern "C" fn on_bell(_: ffi::Terminal, userdata: *mut c_void) {
    with_sink(userdata, (), |sink| {
        #[cfg(test)]
        if sink.panic_on_bell {
            panic!("pánico de prueba en el callback de la campana");
        }
        sink.events.push(Pending::Event(TermEvent::Bell));
    });
}

pub(crate) extern "C" fn on_title_changed(terminal: ffi::Terminal, userdata: *mut c_void) {
    with_sink(userdata, (), |sink| {
        // SAFETY: la terminal es la que llama al callback.
        match unsafe { terminal_string(terminal, sink.data(ffi::DATA_TITLE), "leer el título") } {
            Ok(title) => {
                sink.title.clone_from(&title);
                sink.events.push(Pending::Event(TermEvent::Title(title)));
            }
            Err(error) => sink.record_error(&error),
        }
    });
}

pub(crate) extern "C" fn on_pwd_changed(terminal: ffi::Terminal, userdata: *mut c_void) {
    with_sink(userdata, (), |sink| {
        // SAFETY: la terminal es la que llama al callback.
        match unsafe { terminal_string(terminal, sink.data(ffi::DATA_PWD), "leer el directorio") } {
            Ok(pwd) => sink.events.push(Pending::Event(TermEvent::Cwd(pwd))),
            Err(error) => sink.record_error(&error),
        }
    });
}

pub(crate) extern "C" fn on_render_hold(_: ffi::Terminal, userdata: *mut c_void, held: bool) {
    with_sink(userdata, (), |sink| sink.holds.push(held));
}

pub(crate) extern "C" fn on_notification(
    _: ffi::Terminal,
    userdata: *mut c_void,
    notification: *const ffi::DesktopNotification,
) {
    with_sink(userdata, (), |sink| {
        if notification.is_null() {
            return;
        }
        // SAFETY: la estructura y sus cadenas valen mientras dura el
        // callback.
        let (title, body) = unsafe {
            let notification = &*notification;
            (
                copy_string(notification.title),
                copy_string(notification.body),
            )
        };
        sink.events
            .push(Pending::Event(TermEvent::Notification { title, body }));
    });
}

pub(crate) extern "C" fn on_program_status(
    _: ffi::Terminal,
    userdata: *mut c_void,
    report: *const ffi::ProgramStatus,
) {
    with_sink(userdata, (), |sink| {
        if report.is_null() {
            return;
        }
        // SAFETY: la estructura y sus cadenas valen mientras dura el
        // callback.
        let report = unsafe { &*report };
        let state = match report.state {
            ffi::PROGRAM_STATUS_STATE_IDLE => ProgramState::Idle,
            ffi::PROGRAM_STATUS_STATE_WORKING => ProgramState::Working,
            ffi::PROGRAM_STATUS_STATE_DONE => ProgramState::Done,
            ffi::PROGRAM_STATUS_STATE_BLOCKED => ProgramState::Blocked,
            ffi::PROGRAM_STATUS_STATE_ERROR => ProgramState::Error,
            ffi::PROGRAM_STATUS_STATE_CLEAR => ProgramState::Clear,
            // Un estado que esta versión no conoce no es ninguno de los
            // nuestros: no se avisa.
            _ => return,
        };
        let kind = match report.kind {
            ffi::PROGRAM_STATUS_KIND_PERMISSION => Some(StatusKind::Permission),
            ffi::PROGRAM_STATUS_KIND_QUESTION => Some(StatusKind::Question),
            ffi::PROGRAM_STATUS_KIND_AUTH => Some(StatusKind::Auth),
            _ => None,
        };
        let progress = u8::try_from(report.progress)
            .ok()
            .filter(|percent| *percent <= 100);
        // SAFETY: como arriba.
        let status = unsafe {
            ProgramStatus {
                state,
                kind,
                progress,
                id: copy_string(report.id),
                app: copy_string(report.app),
                title: copy_string(report.title),
                message: copy_string(report.message),
            }
        };
        sink.events
            .push(Pending::Event(TermEvent::ProgramStatus(status)));
    });
}

pub(crate) extern "C" fn on_semantic_prompt(
    terminal: ffi::Terminal,
    userdata: *mut c_void,
    event: *const ffi::SemanticPrompt,
) {
    with_sink(userdata, (), |sink| {
        if event.is_null() {
            return;
        }
        // SAFETY: la estructura vale mientras dura el callback.
        let (kind, has_exit_code, exit_code) =
            unsafe { ((*event).kind, (*event).has_exit_code, (*event).exit_code) };
        let mark = match kind {
            ffi::SEMANTIC_PROMPT_PROMPT_START => PromptMark::PromptStart,
            ffi::SEMANTIC_PROMPT_INPUT_START => PromptMark::InputStart,
            ffi::SEMANTIC_PROMPT_OUTPUT_START => PromptMark::OutputStart,
            ffi::SEMANTIC_PROMPT_COMMAND_END => PromptMark::CommandEnd {
                exit_code: has_exit_code.then_some(exit_code),
            },
            _ => return,
        };
        // SAFETY: la terminal es la que llama al callback.
        match unsafe { prompt_position(terminal, sink) } {
            Ok((cursor_y, scrollback, screen)) => sink.events.push(Pending::Prompt(PromptAt {
                mark,
                cursor_y,
                scrollback: u64::try_from(scrollback).unwrap_or(u64::MAX),
                alternate: screen == ffi::SCREEN_ALTERNATE,
            })),
            Err(error) => sink.record_error(&error),
        }
    });
}

/// Dónde llega una marca de prompt: la fila del cursor, las filas del
/// historial y la pantalla activa. Sin valor, la fila 0, ninguna fila y la
/// principal.
///
/// # Safety
///
/// `terminal` tiene que ser la terminal viva que llama al callback.
unsafe fn prompt_position(
    terminal: ffi::Terminal,
    sink: &Sink,
) -> tg_vt::Result<(u16, usize, i32)> {
    // SAFETY: lo garantiza quien llama; los tres datos son del tipo que dice
    // la cabecera.
    unsafe {
        let cursor_y = terminal_get::<u16>(
            terminal,
            sink.data(ffi::DATA_CURSOR_Y),
            "leer la fila del cursor",
        )?;
        let scrollback = terminal_get::<usize>(
            terminal,
            sink.data(ffi::DATA_SCROLLBACK_ROWS),
            "leer las filas del historial",
        )?;
        let screen = terminal_get::<i32>(
            terminal,
            sink.data(ffi::DATA_ACTIVE_SCREEN),
            "leer la pantalla activa",
        )?;
        Ok((
            cursor_y.unwrap_or(0),
            scrollback.unwrap_or(0),
            screen.unwrap_or(ffi::SCREEN_PRIMARY),
        ))
    }
}

/// Las columnas y las filas de la terminal; `None` si falta alguna.
///
/// # Safety
///
/// `terminal` tiene que ser la terminal viva que llama al callback.
unsafe fn grid_size(terminal: ffi::Terminal, sink: &Sink) -> tg_vt::Result<Option<(u16, u16)>> {
    // SAFETY: lo garantiza quien llama; los dos datos son `uint16_t`.
    unsafe {
        let columns =
            terminal_get::<u16>(terminal, sink.data(ffi::DATA_COLS), "leer las columnas")?;
        let rows = terminal_get::<u16>(terminal, sink.data(ffi::DATA_ROWS), "leer las filas")?;
        Ok(columns.zip(rows))
    }
}

pub(crate) extern "C" fn on_size(
    terminal: ffi::Terminal,
    userdata: *mut c_void,
    out: *mut ffi::SizeReportSize,
) -> bool {
    with_sink(userdata, false, |sink| {
        let Some((cell_width, cell_height)) = sink.cell_px else {
            return false;
        };
        if out.is_null() {
            return false;
        }
        // SAFETY: la terminal es la que llama al callback.
        let (columns, rows) = match unsafe { grid_size(terminal, sink) } {
            Ok(Some(size)) => size,
            // Sin valor, no se contesta.
            Ok(None) => return false,
            Err(error) => {
                sink.record_error(&error);
                return false;
            }
        };
        // SAFETY: `out` es la estructura de salida que presta la biblioteca.
        unsafe {
            *out = ffi::SizeReportSize {
                rows,
                columns,
                cell_width,
                cell_height,
            };
        }
        true
    })
}

pub(crate) extern "C" fn on_color_scheme(
    _: ffi::Terminal,
    userdata: *mut c_void,
    out: *mut i32,
) -> bool {
    with_sink(userdata, false, |sink| {
        if out.is_null() {
            return false;
        }
        // SAFETY: `out` es la salida que presta la biblioteca.
        unsafe { *out = sink.scheme };
        true
    })
}

pub(crate) extern "C" fn on_reset(_: ffi::Terminal, userdata: *mut c_void) {
    with_sink(userdata, (), |sink| {
        // El reinicio quita el título sin llamar al callback del título.
        if !sink.title.is_empty() {
            sink.title.clear();
            sink.events
                .push(Pending::Event(TermEvent::Title(String::new())));
        }
    });
}

pub(crate) extern "C" fn on_unknown_sequence(
    _: ffi::Terminal,
    userdata: *mut c_void,
    sequence: *const ffi::UnknownSequence,
) {
    with_sink(userdata, (), |sink| {
        if sequence.is_null() {
            return;
        }
        // SAFETY: la estructura vale mientras dura el callback. Se lee la
        // etiqueta y, solo si es una de las dos conocidas, el brazo de la
        // unión que le corresponde.
        let (tag, content) = unsafe {
            let sequence = &*sequence;
            match sequence.tag {
                ffi::UNKNOWN_SEQUENCE_OSC => {
                    let osc = sequence.value.osc;
                    (sequence.tag, copy_bytes(osc.content))
                }
                ffi::UNKNOWN_SEQUENCE_APC => {
                    let apc = sequence.value.apc;
                    (sequence.tag, copy_bytes(apc.content))
                }
                // Una etiqueta que esta versión no conoce: la cabecera pide
                // no tocar la unión.
                _ => return,
            }
        };
        #[cfg(test)]
        sink.unknown.push((tag, content.clone()));
        #[cfg(not(test))]
        let _ = (tag, content, sink);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::handles::TerminalHandle;

    #[test]
    fn un_error_al_leer_un_dato_no_se_confunde_con_que_no_haya_valor() {
        let terminal = TerminalHandle::new(10, 3).unwrap();
        let raw = terminal.raw();
        // SAFETY: la terminal está viva y cada dato es del tipo que dice la
        // cabecera; `GHOSTTY_TERMINAL_DATA_INVALID` no escribe nada.
        unsafe {
            assert_eq!(
                terminal_get::<u16>(raw, ffi::DATA_COLS, "leer las columnas").unwrap(),
                Some(10)
            );
            // Sin límite de líneas, la biblioteca dice que no hay valor.
            assert_eq!(
                terminal_get::<usize>(raw, ffi::DATA_SCROLLBACK_MAX_LINES, "leer el límite")
                    .unwrap(),
                None
            );
            let error = terminal_get::<u16>(raw, ffi::DATA_INVALID, "leer algo").unwrap_err();
            assert_eq!(error.operation(), "leer algo");
            assert!(
                error.detail().starts_with("GHOSTTY_INVALID_VALUE"),
                "{error}"
            );
            assert_eq!(
                terminal_string(raw, ffi::DATA_TITLE, "leer el título").unwrap(),
                ""
            );
            let error = terminal_string(raw, ffi::DATA_INVALID, "leer el título").unwrap_err();
            assert!(
                error.detail().starts_with("GHOSTTY_INVALID_VALUE"),
                "{error}"
            );
        }
    }
}
