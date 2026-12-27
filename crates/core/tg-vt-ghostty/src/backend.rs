//! [`GhosttyBackend`]: el `TerminalBackend` sobre libghostty-vt.
//!
//! Viene de `spikes/s3-vt/src/ghostty/mod.rs`, del prototipo S3 (el
//! constructor, `feed`, `resize`, `snapshot`, `drain_events` y
//! `scrollback_text`), rehecho para el trait de `tg-vt`: cada código de
//! resultado se comprueba y sale como [`tg_vt::Error`]; lo que se crea se
//! libera aunque la construcción falle a medias (`handles`); las respuestas
//! salen por `replies` y no como eventos; la retención del modo 2026 la
//! lleva [`SyncHold`]; las líneas llevan numeración absoluta (`numbering`);
//! hay una red contra el fotograma atrasado; `ESC c` devuelve los colores a
//! los del tema (nota 0007); y un programa no puede cambiar las columnas.

use std::ffi::c_void;
use std::ops::RangeInclusive;
use std::ptr;
use std::time::Instant;

use tg_vt::{
    CellPixels, CellPos, CellWidth, ColorScheme, Frame, FrameRow, GridSize, InputConfig,
    InputEvent, KittyKeyboardFlags, LineBounds, LineRange, Modes, MouseTracking, Rgb, Scroll,
    SnapshotKind, SyncHold, TermEvent, TerminalBackend, TerminalColors, TerminalOptions, TextSpan,
};

use crate::check::check;
use crate::ffi;
use crate::handles::{
    FormatterHandle, RenderStateHandle, RowCellsHandle, RowIteratorHandle, TerminalHandle,
};
use crate::input::{self, Encoders};
use crate::numbering::Numbering;
use crate::render::{self, cell_get, row_get};
use crate::scan::{self, Found, Hit, Scanner};
use crate::sink::{self, Pending, Sink, terminal_get};

/// La versión de libghostty-vt con la que se compiló y se prueba este
/// crate. El constructor comprueba que es la de la biblioteca enlazada: la
/// DLL que se cargó en Windows, la estática que va dentro del ejecutable en
/// Linux y macOS.
pub const GHOSTTY_VERSION: &str = "1.0.2";
const VERSION: (usize, usize, usize) = (1, 0, 2);

/// El valor de [`TerminalOptions::resize_pulls_scrollback`] con el
/// pseudoterminal del sistema: si al crecer en filas vuelven a la pantalla
/// filas del historial (`GHOSTTY_TERMINAL_OPT_RESIZE_PULL_SCROLLBACK`).
///
/// Apagada en Windows, donde el pseudoterminal es ConPTY, que lleva su propia
/// pantalla sin historial y no puede traer filas de vuelta (`terminal.h` de
/// la 1.0.2 lo pone como el caso que motivó la opción), y encendida, su valor
/// de serie, en Linux y macOS (nota 0004, «Decisiones (2026-12-17)», punto
/// 3). Paneflow usa el mismo valor, con `portable-pty`
/// (`reference/paneflow/crates/paneflow-host/src/pty.rs:4`).
///
/// El backend pone la opción que recibe, no esta: los valores los decide
/// quien abre el terminal (`TerminalOptions`), y el corpus de `tg-testkit`
/// la deja apagada en todos los sistemas para que sus archivos esperados
/// sean los mismos en los cuatro runners.
pub const RESIZE_PULLS_SCROLLBACK: bool = !cfg!(windows);

/// Lo más que se le da a la biblioteca de una vez dentro de un `feed`: 4096
/// bytes, o menos si antes llegan las filas que puede subir al historial un
/// trozo ([`max_rows_per_piece`]). Así la numeración se pone al día antes de
/// que el historial pueda soltar todas las filas que se seguían (ver
/// `numbering`).
///
/// Lo que sube filas al historial, y cómo se cuenta:
///
/// - Los controles que bajan una fila: LF, VT y FF; e IND y NEL, que son
///   `ESC D` y `ESC E` o, detrás de un `ESC`, los bytes 0x84 y 0x85. Los
///   cuenta [`piece_len`].
/// - El texto que salta de fila al llegar al borde. Una fila gasta tantos
///   bytes de la entrada como columnas, y no hace falta contarla. Pero un
///   programa puede volver al borde con un tabulador, con una secuencia
///   (`CSI n G`, `ESC 8` y otras) o, con el modo 1045, con un retroceso, y
///   bajar una fila con tres o cuatro bytes, a cualquier anchura:
///   [`piece_len`] cuenta los tabuladores, los retrocesos y los `ESC`.
/// - `CSI n b` (REP), que repite el último carácter hasta 65.535 veces: a
///   pocas columnas, una sola puede subir más filas de las que guarda la
///   biblioteca (medido; las cifras, en la nota 0004). Las cuenta
///   [`repeat_rows`]; `feed_inner` corta antes de la que no cabe en el trozo,
///   y parte en varias la que no cabe en ninguno.
/// - Lo que sube hasta una pantalla entera: `CSI n S`, `CSI 22 J`, `CSI 2 J`
///   tras una marca de prompt y las imágenes de kitty. Lo encuentra `scan`
///   (`Found::ScrollUp`) y va siempre en su propio trozo.
/// - Una marca de prompt a media fila, que baja una. También acaba su trozo.
///
/// No se conoce nada más. En `src/terminal/` de la etiqueta `vt-1.0.2` de
/// Ghostty no hay más llamadas a las funciones que suben filas *[leído]*, pero
/// eso no dice de cuántas formas puede volver el cursor al borde: el retroceso
/// con el modo 1045 se le escapó a esa lectura y lo encontró la revisión. Por
/// eso una prueba al azar compara lo que sale de una vez con lo que sale
/// secuencia a secuencia (nota 0004, «Decisiones (2026-12-22), paquete P9,
/// arreglo de la numeración y del texto»).
///
/// Queda un caso, y solo si se pide un límite de bytes, que hoy no pide nadie:
/// una pantalla de una fila, o de más filas que una página, con un color o un
/// grafema distinto en casi todas las celdas (ver [`GhosttyBackend::new`]).
/// Una pantalla no se parte, y de una página tan llena puede no quedar otra.
const MAX_CHUNK: usize = 4096;
/// Lo más que se deja bajar la pantalla en un trozo, a cualquier anchura.
/// Tiene que caber, con las filas de texto de un trozo a una columna (4096),
/// en las [`HISTORY_KEPT_LINES`] que siempre quedan.
const MAX_ROWS_PER_PIECE: usize = 1024;

/// Lo menos que puede valer un límite de bytes: 4 MiB, que son unas diez
/// páginas a cualquier anchura con texto sencillo, y dos si casi todas las
/// celdas llevan un color o un grafema distinto, porque sus páginas crecen
/// (ver [`history_limits`]).
const HISTORY_FLOOR_BYTES: usize = 4 << 20;
/// Las páginas que se le dejan guardar a la biblioteca cuando no hay
/// historial, para la numeración: al podar suelta una, y quedan las filas de
/// las otras dos (ver [`history_limits`]).
const HIDDEN_PAGES: usize = 3;
/// Lo menos que se le da a la biblioteca como límite de líneas cuando hay
/// historial (ver [`history_limits`]).
const HISTORY_FLOOR_LINES: usize = 10_000;
/// Las filas que, como poco, conserva siempre la biblioteca cuando hay
/// historial y no hay un límite de bytes, también justo después de podar: un
/// trozo de `feed` no puede soltar todas las que sigue la numeración.
const HISTORY_KEPT_LINES: usize = 5_000;

/// Lo que ocupa, como mucho, una página del historial de libghostty: 400
/// KiB. libghostty redondea cada página a `std.heap.page_size_min` de Zig
/// (`src/terminal/page.zig`, línea 1977), 4 KiB en x86_64 y 16 KiB en macOS
/// arm64. Medido en P9, en Windows x64: 397.312 bytes (con un límite de
/// bytes, la biblioteca guarda una página más cada 397.312). En macOS arm64,
/// 409.600, que son esos redondeados a 16 KiB *[deducido]*: cuadra con el CI
/// de `macos-15`, donde una página guardaba 2284 filas de 20 columnas y en
/// Windows 2211, 73 filas de 168 bytes más, que son los 12 KiB de diferencia.
const HISTORY_PAGE_BYTES: usize = 400 << 10;
/// Lo que ocupa en una página cada celda, y cada fila además de sus celdas:
/// 8 bytes. Medido en P9, en Windows x64: las filas de una página son,
/// con tres de diferencia como mucho, 371.488 bytes entre `8 × (columnas +
/// 1)`, de 1 a 2000 columnas (23.218 filas con 1, 2211 con 20, 573 con 80,
/// 185 con 250 y 23 con 2000).
const HISTORY_CELL_BYTES: usize = 8;
/// Hasta esta anchura, al menos una fila cabe siempre en una página normal.
/// Con más columnas puede no caber, y entonces libghostty usa una página más
/// grande, de [`HISTORY_WIDE_PAGE_ROWS`] filas (`initialCapacity`, en
/// `src/terminal/PageList.zig`). Medido en P9, en Windows x64: pasa desde
/// 46.435 columnas; en macOS arm64, con páginas de 409.600 bytes, desde unas
/// 47.970 *[deducido]*.
const HISTORY_PAGE_MAX_COLS: u16 = 46_000;
/// Las filas de esas páginas más grandes (`std_capacity.rows`, en
/// `src/terminal/page.zig`). Medido en P9, en Windows x64: 215 a 46.435,
/// 50.000 y 65.535 columnas.
const HISTORY_WIDE_PAGE_ROWS: usize = 215;

/// Una cota de las filas que guarda una página del historial con `cols`
/// columnas: las que caben en [`HISTORY_PAGE_BYTES`] con
/// [`HISTORY_CELL_BYTES`] por celda y por fila. Pasa de las medidas en
/// Windows x64 en un 10 % o poco más (25.600 con 1 columna, 2439 con 20, 633
/// con 80, 204 con 250 y 26 con 2000), y de las deducidas para macOS arm64
/// en un 7 %. Con más de [`HISTORY_PAGE_MAX_COLS`], las de una página de las
/// grandes. Un test la compara con las filas que guarda de verdad la
/// biblioteca a varias anchuras, en cada sistema.
fn page_rows_bound(cols: u16) -> usize {
    if cols > HISTORY_PAGE_MAX_COLS {
        return HISTORY_WIDE_PAGE_ROWS;
    }
    HISTORY_PAGE_BYTES.div_ceil(HISTORY_CELL_BYTES * (usize::from(cols) + 1))
}

/// Las filas que guarda, como poco, una página del historial con `cols`
/// columnas: algo más de la mitad de [`page_rows_bound`]. Con muchos estilos
/// o grafemas, libghostty deja una página en el 68 % de las filas normales,
/// para que quepa en los mismos bytes (`growCapacity`, en
/// `src/terminal/PageList.zig`), y la cota pasa de las normales en un 10 %.
fn page_rows_floor(cols: u16) -> usize {
    page_rows_bound(cols) * 11 / 20
}

/// Los límites del historial que se le dan a la biblioteca y cuántas líneas
/// de él se enseñan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct HistoryLimits {
    /// `GHOSTTY_TERMINAL_OPT_SCROLLBACK_MAX_LINES`.
    lines: usize,
    /// `GHOSTTY_TERMINAL_OPT_SCROLLBACK_MAX_BYTES`.
    bytes: usize,
    /// Cuántas líneas del historial se enseñan como mucho: las pedidas.
    shown: u64,
    /// Cuántas filas conserva siempre la biblioteca, se escriba lo que se
    /// escriba: si suben menos, no se pierde la última que había en la
    /// pantalla.
    kept: usize,
}

impl HistoryLimits {
    /// Los mismos, con sitio para `rows` filas más. Son las de la pantalla:
    /// quitar filas manda al historial hasta una pantalla entera de golpe, y si
    /// la biblioteca podase en ese momento se llevaría las filas por las que se
    /// cuentan las líneas (nota 0004, «Encoger la pantalla (2026-12-25)»).
    fn with_screen(self, rows: u16) -> Self {
        Self {
            lines: self.lines.saturating_add(usize::from(rows)),
            ..self
        }
    }
}

/// Lo más que la biblioteca guarda de una secuencia APC (1 MiB), contra una
/// entrada sin fin. Es el valor de Paneflow (`MAX_APC_BYTES`,
/// `constructor.rs:12`). Con las imágenes apagadas no se ve desde fuera
/// (medido en P9): con 4 bytes, un APC desconocido llega igual al callback,
/// cortado a [`UNKNOWN_MAX_BYTES`], y los tests pasan; se pone por lo que
/// dice la cabecera.
const APC_MAX_BYTES: usize = 1024 * 1024;
/// Lo más que guarda de una secuencia APC de imágenes de kitty cuando las
/// imágenes están apagadas (`kitty_image_storage_limit` a 0, nota 0004,
/// punto 4): nada. Es el valor de Paneflow (`constructor.rs:195`). Con las
/// imágenes encendidas se deja el de la biblioteca: con 0, ni siquiera la
/// consulta de imágenes llegaría a contestarse (medido en P9).
const APC_MAX_BYTES_KITTY_OFF: usize = 0;
/// Lo más que pasa al callback de secuencias desconocidas. Hasta 2048 bytes
/// la biblioteca no reserva memoria para un OSC desconocido (`terminal.h`,
/// `GHOSTTY_TERMINAL_OPT_UNKNOWN_MAX_BYTES`); es el valor del prototipo S3.
const UNKNOWN_MAX_BYTES: usize = 2048;
/// Lo más que puede acumular una escritura en el portapapeles por el
/// protocolo de kitty (OSC 5522): 100 KiB, el valor de Paneflow
/// (`callback_ffi.rs:15`). El backend no instala el callback que escribiría
/// en el portapapeles, así que no llega nada a él; el límite solo acota la
/// memoria que puede pedir el programa.
const CLIPBOARD_WRITE_MAX_BYTES: usize = 100 * 1024;

/// Lo que se le da a la biblioteca detrás de `ESC c` para que el texto, el
/// fondo y el cursor vuelvan a los colores por defecto: `OSC 110`, `111` y
/// `112`. Ella devuelve la paleta, pero conserva esos tres si los cambió el
/// programa (nota 0007, punto 3.5 y M5). No contestan nada.
const RESET_COLORS: &[u8] = b"\x1b]110\x1b\\\x1b]111\x1b\\\x1b]112\x1b\\";

/// DECSC: guarda el cursor donde está.
const SAVE_CURSOR: &[u8] = b"\x1b7";

/// CAN: la biblioteca olvida la secuencia que tiene a medias, sin escribir
/// nada (medido en P10).
const CANCEL: &[u8] = b"\x18";

/// Un backend de terminal sobre libghostty-vt 1.0.2.
///
/// Los campos se sueltan en el orden en que están escritos: primero lo que
/// apunta a la terminal, después la terminal y lo último el `Sink` que usan
/// sus callbacks.
///
/// # Los colores
///
/// Con [`set_default_colors`](TerminalBackend::set_default_colors) contesta a
/// las consultas de color (`OSC 4`, `10`, `11`, `12` y `21`) con los colores
/// que se le dieron, o con los que el programa haya cambiado, y `ESC c`
/// vuelve a los que se le dieron. El reinicio suave (`CSI ! p`) devuelve la
/// paleta y conserva el texto, el fondo y el cursor que cambió el programa.
///
/// Antes de la primera llamada no hay ningún texto, fondo ni cursor puesto:
/// no contesta a `OSC 10`, `11` ni `12`, y a `OSC 21` contesta con los tres
/// vacíos; la paleta es la de serie de Ghostty. Lo que el programa cambie sí
/// se contesta, y si cambia el texto y no el cursor, `OSC 12` contesta con el
/// color del texto. `ESC c` conserva entonces su texto, su fondo y su cursor.
/// Por eso quien lleva el backend le da los colores antes del primer `feed`.
///
/// # Las columnas
///
/// Las decide quien lleva el backend, con
/// [`resize`](TerminalBackend::resize). Un programa no puede cambiarlas a 132
/// ni a 80 con `CSI ? 3 h` y `CSI ? 3 l` (DECCOLM): el modo que lo permite,
/// `CSI ? 40 h`, no se enciende nunca, y si pregunta por él se le contesta
/// que está apagado.
pub struct GhosttyBackend {
    numbering: Numbering,
    encoders: Encoders,
    render: RenderStateHandle,
    rows_iter: RowIteratorHandle,
    cells: RowCellsHandle,
    terminal: TerminalHandle,
    sink: SinkBox,
    size: GridSize,
    /// Las opciones con las que se creó, para volver a poner el límite de
    /// líneas del historial al cambiar de columnas.
    options: TerminalOptions,
    /// El límite de líneas del historial que tiene ahora la biblioteca.
    history_lines: usize,
    input: InputConfig,
    scanner: Scanner,
    hits: Vec<Hit>,
    sync: SyncHold,
    /// win32-input-mode (`?9001`), que libghostty no conoce y lleva el
    /// backend con lo que encuentra `scan`.
    win32_input: bool,
    /// Ya se le dieron colores con `set_default_colors`: desde entonces,
    /// `ESC c` vuelve a ellos.
    has_colors: bool,
    /// El siguiente fotograma sale de un estado de render nuevo: desde el anterior, el
    /// modo 2027 cambió, o pudo cambiar.
    fresh_render: bool,
    /// El último fotograma entregado, completo.
    delivered: Option<Frame>,
    events: Vec<TermEvent>,
    /// El fallo de una llamada anterior que dejó la terminal en un estado
    /// que no se conoce. Desde entonces todo devuelve ese error.
    failure: Option<tg_vt::Error>,
}

/// El `Sink` de los callbacks, creado con `Box::into_raw` para que su
/// dirección no cambie mientras la terminal lo use.
struct SinkBox(*mut Sink);

impl SinkBox {
    fn new() -> Self {
        Self(Box::into_raw(Box::new(Sink::new())))
    }

    fn userdata(&self) -> *mut c_void {
        self.0.cast()
    }

    /// El `Sink`, fuera de cualquier llamada a la biblioteca.
    fn get(&mut self) -> &mut Sink {
        // SAFETY: el puntero viene de `Box::into_raw` y vale hasta `drop`.
        // Los callbacks solo lo usan dentro de una llamada a la biblioteca, y
        // el backend no llama a la biblioteca mientras tiene este préstamo,
        // que no sale de una sentencia.
        unsafe { &mut *self.0 }
    }

    fn get_ref(&self) -> &Sink {
        // SAFETY: como en `get`.
        unsafe { &*self.0 }
    }
}

impl Drop for SinkBox {
    fn drop(&mut self) {
        // SAFETY: el puntero viene de `Box::into_raw` y se libera aquí, una
        // vez, después de la terminal, que es la única que lo usaba.
        drop(unsafe { Box::from_raw(self.0) });
    }
}

/// Pone una opción de la terminal.
///
/// # Safety
///
/// `value` apunta a un valor del tipo que la cabecera documenta para
/// `option` y vive durante la llamada; la biblioteca lo copia.
unsafe fn set_option(
    terminal: &TerminalHandle,
    option: i32,
    value: *const c_void,
    what: &str,
) -> tg_vt::Result<()> {
    // SAFETY: lo garantiza quien llama.
    let code = unsafe { ffi::ghostty_terminal_set(terminal.raw(), option, value) };
    check(code, what)
}

/// Si `row` acaba en el hueco de un carácter ancho que no cupo y pasó a la
/// fila siguiente.
fn ends_in_spacer_head(row: &FrameRow) -> bool {
    row.cells
        .last()
        .is_some_and(|cell| cell.width == CellWidth::SpacerHead)
}

/// Un color, como lo quiere la biblioteca.
fn library_color(Rgb { r, g, b }: Rgb) -> ffi::ColorRgb {
    ffi::ColorRgb { r, g, b }
}

/// Los límites del historial que se le dan a la biblioteca con `cols`
/// columnas, y cuántas líneas de él se enseñan.
///
/// libghostty poda el historial por páginas enteras: cuando el historial
/// pasaría del límite de líneas, suelta la página más antigua. Así que, con
/// un límite de más de una página, guarda entre el límite y el límite menos
/// las filas de una página, menos una (medido en P9, en Windows x64, a
/// dieciséis anchuras de 1 a 2000 columnas y con límites de 2000, 10.000 y
/// 20.000: con 10.000 a 20 columnas, entre 7790 y 10.000); con uno menor,
/// entre una fila y una página. Y las filas de una página cambian con las
/// columnas (4222 a 10, 2211 a 20, 573 a 80 y 185 a 250, en Windows x64) y
/// con el sistema: en macOS arm64 las páginas son de 16 KiB y no de 4 (ver
/// [`HISTORY_PAGE_BYTES`]), y con 10.000 líneas a 20 columnas el CI de
/// `macos-15` enseñaba 9712 líneas donde Windows enseñaba 9785.
///
/// Para que lo que se enseña no dependa de eso, a la biblioteca se le dan
/// las líneas pedidas más una página a esa anchura, por arriba
/// ([`page_rows_bound`]), y se enseñan las pedidas. Las que guarda de más no
/// se enseñan: una línea que dejó de enseñarse no vuelve a hacerlo, salvo que
/// un cambio de tamaño la suba a la pantalla (ver `numbering`). Las líneas
/// son filas de la pantalla: una línea larga partida en varias filas cuenta
/// varias.
///
/// **Garantiza**, mientras el historial no pase del límite de bytes, que las
/// líneas que se enseñan son las mismas en los tres sistemas, a cualquier
/// anchura y se mire cuando se mire: la biblioteca guarda al menos el límite
/// menos una página, que son las pedidas o más. Al cambiar el número de
/// columnas el límite de líneas se pone otra vez, con la página de la
/// anchura nueva (ver `resize`). Son exactamente las pedidas en cuanto las
/// hay, y todas las que haya hasta entonces, salvo en dos casos, y solo
/// hasta que se escriben las que faltan:
///
/// - tras crecer en filas trayendo historial
///   ([`TerminalOptions::resize_pulls_scrollback`]) son las pedidas menos
///   las que pasaron a la pantalla;
/// - tras ensanchar con líneas partidas son las mismas líneas de antes, que
///   al juntarse ocupan menos filas.
///
/// **No garantiza**:
///
/// - nada con un límite de bytes pedido que se alcance antes: entonces se
///   enseña lo que guarde la biblioteca, menos de lo pedido;
/// - cuánta memoria exacta: la biblioteca guarda hasta [`page_rows_bound`]
///   filas más de las pedidas, que es como mucho una página más (medido en
///   P9, en Windows x64, con 10.000 líneas: una página de 397.312 bytes más
///   a 10, 20, 80, 250 y 1000 columnas, de 3 páginas a 4 a 10 columnas y de
///   18 a 19 a 80; ninguna a 1 y a 3, donde la biblioteca ya guardaba una
///   página entera, más de lo pedido);
/// - qué números llevan las líneas tras estrecharse: la primera que guarda
///   la biblioteca conserva el suyo, y las demás cuentan desde ella, también
///   las que no se enseñan ([`tg_vt::LineBounds`] ya los da por caducados);
/// - una fila de más o de menos con una línea partida tan larga que la poda
///   se llevó su principio: al cambiar de columnas, sus filas se rehacen
///   desde lo que quede;
/// - lo mismo si las columnas cambian varias veces con la pantalla
///   alternativa puesta, como al estrechar y ensanchar la ventana con vim
///   abierto: hasta salir de ella no se puede seguir la primera línea que se
///   enseña, y si la poda se la lleva se enseñan todas las que queden, hasta
///   las pedidas.
///
/// Las columnas de la biblioteca son siempre las del backend, así que el
/// límite es el de la anchura que hay: un programa no puede cambiarlas con
/// DECCOLM (ver `feed_inner`). Hasta P10 sí podía, y con 10.000 líneas
/// pedidas se llegaban a enseñar 9632.
///
/// Además, el límite de líneas nunca baja de [`HISTORY_FLOOR_LINES`] ni de
/// una página más [`HISTORY_KEPT_LINES`], ni el de bytes de
/// [`HISTORY_FLOOR_BYTES`]: con un historial de una página, al podarlo la
/// biblioteca suelta de golpe todo lo que tenía, con las referencias que
/// sigue la numeración (ver `numbering`). Sin historial (0 líneas o 0 bytes)
/// no se enseña ninguna, y basta con que la biblioteca guarde
/// [`HIDDEN_PAGES`], para la numeración.
///
/// Lo que conserva siempre ([`HistoryLimits::kept`]) decide de cuánto es cada
/// trozo de `feed`. Con un límite de líneas se sabe: el límite menos una
/// página, además de la pantalla. Con uno de bytes, solo una página y de las
/// cortas: con un color distinto en cada celda, una página crece hasta que no
/// caben más de dos en 4 MiB (medido a siete anchuras). Por eso sin historial
/// el límite es de líneas; hasta el arreglo del 2026-12-22 eran 4 MiB, y con
/// ese contenido la numeración perdía líneas (nota 0004).
///
/// Antes de P9 (arreglo del CI de macOS), con 10.000 líneas pedidas o más se
/// le daban las pedidas y se enseñaba lo que guardara, hasta una página
/// menos y distinto en cada sistema.
fn history_limits(options: TerminalOptions, cols: u16) -> HistoryLimits {
    let requested = if options.scrollback_max_bytes == Some(0) {
        0
    } else {
        options.scrollback_lines
    };
    if requested == 0 {
        return HistoryLimits {
            lines: HIDDEN_PAGES * page_rows_bound(cols),
            bytes: usize::MAX,
            shown: 0,
            kept: (HIDDEN_PAGES - 1) * page_rows_bound(cols),
        };
    }
    let bytes = options
        .scrollback_max_bytes
        .unwrap_or(usize::MAX)
        .max(HISTORY_FLOOR_BYTES);
    let lines = requested
        .max(HISTORY_KEPT_LINES)
        .saturating_add(page_rows_bound(cols))
        .max(HISTORY_FLOOR_LINES);
    HistoryLimits {
        lines,
        bytes,
        shown: u64::try_from(requested).unwrap_or(u64::MAX),
        kept: if options.scrollback_max_bytes.is_some() {
            page_rows_floor(cols)
        } else {
            HISTORY_KEPT_LINES
        },
    }
}

/// Cuántas filas se deja subir al historial en un trozo si la biblioteca
/// conserva siempre `kept`: tres cuartas partes, para que quepan también las
/// del texto que salta de fila, sin pasar de [`MAX_ROWS_PER_PIECE`] ni bajar
/// de una.
fn max_rows_per_piece(kept: usize) -> usize {
    (kept / 4 * 3).clamp(1, MAX_ROWS_PER_PIECE)
}

/// Cuántas veces cabe en una fila de `cols` columnas un carácter ancho, que
/// es del que menos caben. En una columna no cabe ninguno, y cada uno deja
/// una fila.
fn repeats_per_row(cols: u16) -> usize {
    usize::from(cols / 2).max(1)
}

/// Cuántas filas puede bajar, como mucho, repetir `count` veces el último
/// carácter con `cols` columnas.
fn repeat_rows(count: usize, cols: u16) -> usize {
    count.div_ceil(repeats_per_row(cols))
}

/// Cuántos bytes de `bytes` van en el siguiente trozo: hasta [`MAX_CHUNK`], y
/// no más de `max_rows` bytes de los que hacen bajar una fila, que son LF, VT,
/// FF, el tabulador, el retroceso y `ESC`.
///
/// El tabulador y el retroceso no la bajan ellos, sino el texto que los sigue,
/// si llevan el cursor al final de una fila. El retroceso solo lo hace con el
/// modo 1045, y aquí no se mira si está encendido.
///
/// Un `ESC` empieza una secuencia, y una secuencia baja una fila como mucho:
/// ella misma (IND, NEL) o el texto que la sigue, si lleva el cursor a la
/// última columna. Las que bajan más las encuentra `scan`. Casi ninguna lo
/// hace, pero contar de más solo acaba el trozo antes, y así no hay que mirar
/// aquí cuál es. Los controles C1 de 8 bits solo valen detrás de un `ESC`, que
/// ya cuenta.
fn piece_len(bytes: &[u8], max_rows: usize) -> usize {
    let mut rows = 0;
    for (index, &byte) in bytes.iter().take(MAX_CHUNK).enumerate() {
        if matches!(byte, 0x08..=0x0c | 0x1b) {
            rows += 1;
            if rows >= max_rows {
                return index + 1;
            }
        }
    }
    bytes.len().min(MAX_CHUNK)
}

/// Comprueba que la biblioteca enlazada es la versión fijada.
fn check_version() -> tg_vt::Result<()> {
    let mut parts = [0usize; 3];
    for (part, data) in parts.iter_mut().zip([
        ffi::BUILD_INFO_VERSION_MAJOR,
        ffi::BUILD_INFO_VERSION_MINOR,
        ffi::BUILD_INFO_VERSION_PATCH,
    ]) {
        // SAFETY: los tres datos son `size_t`.
        let code = unsafe { ffi::ghostty_build_info(data, ptr::from_mut(part).cast()) };
        check(code, "leer la versión de libghostty-vt")?;
    }
    if (parts[0], parts[1], parts[2]) != VERSION {
        return Err(tg_vt::Error::new(
            "comprobar la versión de libghostty-vt",
            format!(
                "la biblioteca cargada es la {}.{}.{} y este backend es para la {GHOSTTY_VERSION}",
                parts[0], parts[1], parts[2]
            ),
        ));
    }
    Ok(())
}

impl GhosttyBackend {
    /// Un backend de `size` con las opciones `options` y la regla de entrada
    /// `input`.
    ///
    /// Antes del primer [`resize`](TerminalBackend::resize) no sabe cuánto
    /// mide una celda en píxeles: hasta entonces no contesta a las consultas
    /// de tamaño en píxeles ni escribe el aviso de tamaño al encender el modo
    /// 2048. Y antes de
    /// [`set_default_colors`](TerminalBackend::set_default_colors) no tiene
    /// los colores del tema: lo que contesta entonces lo dice
    /// [`GhosttyBackend`], en «Los colores».
    ///
    /// # Cuánto historial se enseña
    ///
    /// Las [`scrollback_lines`](TerminalOptions::scrollback_lines) líneas
    /// pedidas en cuanto las hay, contando filas de la pantalla: una línea
    /// larga partida en tres cuenta tres. Más líneas de las pedidas no se
    /// enseñan nunca, y menos, en los casos que dice la documentación de esa
    /// opción:
    ///
    /// - si antes se llega al límite de bytes;
    /// - con la pantalla alternativa activa, ninguna;
    /// - tras `CSI 3 J` y tras `ESC c`, que vacían el historial;
    /// - tras crecer en filas con
    ///   [`resize_pulls_scrollback`](TerminalOptions::resize_pulls_scrollback),
    ///   que pasa líneas del historial a la pantalla, y tras ensanchar con
    ///   líneas partidas, que al juntarse ocupan menos filas; en los dos,
    ///   hasta que se escriben las que faltan.
    ///
    /// El límite de bytes,
    /// [`scrollback_max_bytes`](TerminalOptions::scrollback_max_bytes), no
    /// baja de 4 MiB, que son unas 1700 filas de 250 columnas o 5500 de 80:
    /// uno menor cuenta como 4 MiB, y entonces se enseñan más líneas de las
    /// que cabrían en los bytes pedidos. Solo 0 es distinto: es no tener
    /// historial, igual que pedir 0 líneas.
    ///
    /// Hay dos casos en que, tras cambiar las columnas, pueden salir otras
    /// líneas que antes, sin pasar de las pedidas:
    ///
    /// - una fila de más o de menos, si se podó el principio de una línea
    ///   partida muy larga;
    /// - más líneas viejas que antes, si las columnas cambian varias veces
    ///   con la pantalla alternativa puesta.
    ///
    /// La biblioteca guarda más de lo que se enseña, y ocupa esa memoria: las
    /// líneas pedidas y hasta una página más, o 10.000 si son menos, sin pasar
    /// del límite de bytes; y tres o cuatro páginas si no hay historial, de
    /// unos 400 KiB cada una con texto sencillo.
    ///
    /// # La numeración con un límite de bytes
    ///
    /// Con [`scrollback_max_bytes`](TerminalOptions::scrollback_max_bytes), la
    /// numeración de las líneas puede quedarse corta o pasarse si casi todas
    /// las celdas llevan un color o un grafema distinto y la pantalla es de
    /// una sola fila o tiene más celdas que las 46.000 de una página, como
    /// 2000 por 24 (medido). Entonces en 4 MiB no caben dos páginas de esas, y
    /// no queda ninguna fila por la que contar. Sin ese límite, no pasa.
    pub fn new(
        size: GridSize,
        options: TerminalOptions,
        input: InputConfig,
    ) -> tg_vt::Result<Self> {
        check_version()?;
        // El `Sink` se crea antes que la terminal para que, si algo falla a
        // medias, se suelte después de ella: Rust suelta las variables al
        // revés de como se declaran.
        let sink = SinkBox::new();
        let terminal = TerminalHandle::new(size.cols(), size.rows())?;
        let history = history_limits(options, size.cols()).with_screen(size.rows());
        Self::configure(&terminal, &sink, options, history)?;

        let encoders = Encoders::new()?;
        let render = RenderStateHandle::new()?;
        let rows_iter = RowIteratorHandle::new()?;
        let cells = RowCellsHandle::new()?;
        let numbering = Numbering::new(&terminal, size, history.shown)?;
        Ok(Self {
            numbering,
            encoders,
            render,
            rows_iter,
            cells,
            terminal,
            sink,
            size,
            options,
            history_lines: history.lines,
            input,
            scanner: Scanner::new(),
            hits: Vec::new(),
            sync: SyncHold::new(),
            win32_input: false,
            has_colors: false,
            fresh_render: true,
            delivered: None,
            events: Vec::new(),
            failure: None,
        })
    }

    /// Pone las opciones y los callbacks de la terminal.
    fn configure(
        terminal: &TerminalHandle,
        sink: &SinkBox,
        options: TerminalOptions,
        history: HistoryLimits,
    ) -> tg_vt::Result<()> {
        let HistoryLimits { lines, bytes, .. } = history;
        let grapheme = ffi::ModeConfig {
            mode: ffi::dec_mode(scan::GRAPHEME_CLUSTER),
            value: options.grapheme_clustering,
        };
        // La que se pide, no la del sistema: ver [`RESIZE_PULLS_SCROLLBACK`].
        let pull = options.resize_pulls_scrollback;
        let images = options.kitty_image_storage_limit;
        let off = false;
        // El de la biblioteca no parpadea, y el de un terminal sí: que lo haga de
        // verdad lo decide la vista, con el ajuste del usuario.
        let cursor_blinks = true;
        let apc = APC_MAX_BYTES;
        let apc_kitty = APC_MAX_BYTES_KITTY_OFF;
        // Un puntero nulo deja el límite de la biblioteca (`terminal.h`).
        let apc_kitty_ptr: *const c_void = if images == 0 {
            ptr::from_ref(&apc_kitty).cast()
        } else {
            ptr::null()
        };
        let unknown = UNKNOWN_MAX_BYTES;
        let clipboard = CLIPBOARD_WRITE_MAX_BYTES;

        let write_pty: ffi::WritePtyFn = sink::on_write_pty;
        let bell: ffi::NotifyFn = sink::on_bell;
        let title: ffi::NotifyFn = sink::on_title_changed;
        let pwd: ffi::NotifyFn = sink::on_pwd_changed;
        let size: ffi::SizeFn = sink::on_size;
        let scheme: ffi::ColorSchemeFn = sink::on_color_scheme;
        let hold: ffi::RenderHoldFn = sink::on_render_hold;
        let notification: ffi::DesktopNotificationFn = sink::on_notification;
        let status: ffi::ProgramStatusFn = sink::on_program_status;
        let prompt: ffi::SemanticPromptFn = sink::on_semantic_prompt;
        let reset: ffi::NotifyFn = sink::on_reset;
        let unknown_fn: ffi::UnknownSequenceFn = sink::on_unknown_sequence;

        let values: [(i32, *const c_void, &str); 25] = [
            (
                ffi::OPT_USERDATA,
                sink.userdata(),
                "registrar los datos de los callbacks",
            ),
            (
                ffi::OPT_SCROLLBACK_MAX_LINES,
                ptr::from_ref(&lines).cast(),
                "poner el límite de líneas del historial",
            ),
            (
                ffi::OPT_SCROLLBACK_MAX_BYTES,
                ptr::from_ref(&bytes).cast(),
                "poner el límite de bytes del historial",
            ),
            (
                ffi::OPT_MODE_DEFAULT,
                ptr::from_ref(&grapheme).cast(),
                "poner el modo 2027 de serie",
            ),
            (
                ffi::OPT_DEFAULT_CURSOR_BLINK,
                ptr::from_ref(&cursor_blinks).cast(),
                "hacer que el cursor de serie parpadee",
            ),
            (
                ffi::OPT_RESIZE_PULL_SCROLLBACK,
                ptr::from_ref(&pull).cast(),
                "decir si un cambio de tamaño trae filas del historial",
            ),
            (
                ffi::OPT_KITTY_IMAGE_STORAGE_LIMIT,
                ptr::from_ref(&images).cast(),
                "poner el límite de las imágenes de kitty",
            ),
            (
                ffi::OPT_KITTY_IMAGE_MEDIUM_FILE,
                ptr::from_ref(&off).cast(),
                "apagar las imágenes de kitty desde archivos",
            ),
            (
                ffi::OPT_KITTY_IMAGE_MEDIUM_TEMP_FILE,
                ptr::null(),
                "apagar las imágenes de kitty desde archivos temporales",
            ),
            (
                ffi::OPT_KITTY_IMAGE_MEDIUM_SHARED_MEM,
                ptr::from_ref(&off).cast(),
                "apagar las imágenes de kitty desde memoria compartida",
            ),
            (
                ffi::OPT_APC_MAX_BYTES,
                ptr::from_ref(&apc).cast(),
                "poner el límite de las secuencias APC",
            ),
            (
                ffi::OPT_APC_MAX_BYTES_KITTY,
                apc_kitty_ptr,
                "poner el límite de las secuencias APC de kitty",
            ),
            (
                ffi::OPT_UNKNOWN_MAX_BYTES,
                ptr::from_ref(&unknown).cast(),
                "poner el límite de las secuencias desconocidas",
            ),
            (
                ffi::OPT_CLIPBOARD_WRITE_MAX_BYTES,
                ptr::from_ref(&clipboard).cast(),
                "poner el límite de las escrituras en el portapapeles",
            ),
            (
                ffi::OPT_WRITE_PTY,
                write_pty as *const c_void,
                "registrar las respuestas",
            ),
            (ffi::OPT_BELL, bell as *const c_void, "registrar la campana"),
            (
                ffi::OPT_TITLE_CHANGED,
                title as *const c_void,
                "registrar el título",
            ),
            (
                ffi::OPT_PWD_CHANGED,
                pwd as *const c_void,
                "registrar el directorio",
            ),
            (
                ffi::OPT_SIZE,
                size as *const c_void,
                "registrar las consultas de tamaño",
            ),
            (
                ffi::OPT_COLOR_SCHEME,
                scheme as *const c_void,
                "registrar las consultas de tema",
            ),
            (
                ffi::OPT_RENDER_HOLD,
                hold as *const c_void,
                "registrar la retención",
            ),
            (
                ffi::OPT_DESKTOP_NOTIFICATION,
                notification as *const c_void,
                "registrar los avisos",
            ),
            (
                ffi::OPT_PROGRAM_STATUS,
                status as *const c_void,
                "registrar el estado del programa",
            ),
            (
                ffi::OPT_SEMANTIC_PROMPT,
                prompt as *const c_void,
                "registrar las marcas de prompt",
            ),
            (
                ffi::OPT_RESET,
                reset as *const c_void,
                "registrar el reinicio",
            ),
        ];
        for (option, value, what) in values {
            // SAFETY: cada valor es del tipo que la cabecera documenta para su
            // opción y vive hasta el final de esta función; la biblioteca
            // copia los valores. Los callbacks son funciones `extern "C"` con
            // la firma de su tipo, y el `Sink` vive más que la terminal.
            unsafe { set_option(terminal, option, value, what)? };
        }
        // SAFETY: como arriba.
        unsafe {
            set_option(
                terminal,
                ffi::OPT_UNKNOWN_SEQUENCE,
                unknown_fn as *const c_void,
                "registrar las secuencias desconocidas",
            )
        }
    }

    /// El error de una llamada anterior, si dejó la terminal en un estado
    /// que no se conoce.
    fn ensure_healthy(&self) -> tg_vt::Result<()> {
        match &self.failure {
            Some(error) => Err(error.clone()),
            None => Ok(()),
        }
    }

    /// Recoge el fallo de un callback, si hubo uno (un pánico o un código de
    /// error al leer la terminal), como error que se queda.
    fn take_callback_failure(&mut self, operation: &str) -> tg_vt::Result<()> {
        if let Some(message) = self.sink.get().failure.take() {
            let error = tg_vt::Error::new(operation, message);
            self.failure = Some(error.clone());
            return Err(error);
        }
        Ok(())
    }

    /// Apunta un error que deja la terminal en un estado que no se conoce.
    fn fail<T>(&mut self, result: tg_vt::Result<T>) -> tg_vt::Result<T> {
        if let Err(error) = &result {
            self.failure = Some(error.clone());
        }
        result
    }

    /// Cambia el tamaño de la terminal a `size`, con el límite de líneas del
    /// historial de la anchura nueva.
    ///
    /// Las filas de una página del historial dependen de las columnas (ver
    /// [`history_limits`]), así que el límite cambia con ellas. Si sube (hay
    /// menos columnas), se sube antes, para que la biblioteca, al rehacer las
    /// filas a la anchura nueva, no pode con el límite de antes, que se queda
    /// corto con las páginas nuevas. Si baja, se baja después, cuando las
    /// páginas ya son de la anchura nueva: bajado antes, podaría páginas de
    /// la anchura vieja, que pueden tener más filas que el margen nuevo.
    ///
    /// Antes se quita de en medio lo que haría que la biblioteca mandase al
    /// historial el texto en vez de las filas en blanco de debajo (nota 0004,
    /// «Encoger la pantalla (2026-12-25)»): las referencias de la numeración, y
    /// el cursor que guardó al entrar un programa que ya salió de la
    /// alternativa, que se guarda otra vez donde está ahora.
    fn resize_inner(&mut self, size: GridSize, cell_px: CellPixels) -> tg_vt::Result<()> {
        let lines = history_limits(self.options, size.cols())
            .with_screen(self.size.rows().max(size.rows()))
            .lines;
        if lines > self.history_lines {
            self.set_history_lines(lines)?;
        }
        if self.scanner.saved_cursor_is_spent() && !self.numbering.alternate() {
            self.vt_write(SAVE_CURSOR);
        }
        self.numbering.before_resize();
        // SAFETY: la terminal está viva. Los callbacks que se disparen dentro
        // solo tocan el `Sink`.
        let code = unsafe {
            ffi::ghostty_terminal_resize(
                self.terminal.raw(),
                size.cols(),
                size.rows(),
                u32::from(cell_px.width()),
                u32::from(cell_px.height()),
            )
        };
        check(code, "cambiar el tamaño")?;
        self.size = size;
        // Un cambio de tamaño cierra la retención, como hace libghostty.
        self.sync.close();
        if lines < self.history_lines {
            self.set_history_lines(lines)?;
        }
        self.after_segment(None)
    }

    /// Pone el límite de líneas del historial de la biblioteca. Si baja, la
    /// biblioteca suelta enseguida las páginas que sobran (`terminal.h`,
    /// `GHOSTTY_TERMINAL_OPT_SCROLLBACK_MAX_LINES`).
    fn set_history_lines(&mut self, lines: usize) -> tg_vt::Result<()> {
        // SAFETY: el valor es un `size_t`, como pide la opción, y vive
        // durante la llamada; la biblioteca lo copia.
        unsafe {
            set_option(
                &self.terminal,
                ffi::OPT_SCROLLBACK_MAX_LINES,
                ptr::from_ref(&lines).cast(),
                "poner el límite de líneas del historial",
            )?;
        }
        self.history_lines = lines;
        Ok(())
    }

    /// El valor de un modo privado de DEC que libghostty conoce.
    fn mode(&self, number: u16) -> tg_vt::Result<bool> {
        let mut config = ffi::ModeConfig {
            mode: ffi::dec_mode(number),
            value: false,
        };
        // SAFETY: la terminal está viva; la estructura es de entrada y
        // salida, del tipo que dice la cabecera.
        let code = unsafe {
            ffi::ghostty_terminal_get(
                self.terminal.raw(),
                ffi::DATA_MODE,
                ptr::from_mut(&mut config).cast(),
            )
        };
        check(code, "leer un modo")?;
        Ok(config.value)
    }

    /// Los modos de ahora.
    fn modes(&self) -> tg_vt::Result<Modes> {
        // SAFETY: la terminal está viva; los datos son de los tipos que dice
        // la cabecera. Sin valor, la pantalla principal y ningún flag.
        let (screen, kitty) = unsafe {
            (
                terminal_get::<i32>(
                    self.terminal.raw(),
                    ffi::DATA_ACTIVE_SCREEN,
                    "leer la pantalla activa",
                )?,
                terminal_get::<u8>(
                    self.terminal.raw(),
                    ffi::DATA_KITTY_KEYBOARD_FLAGS,
                    "leer los flags del teclado kitty",
                )?,
            )
        };
        let mouse_tracking = if self.mode(1003)? {
            MouseTracking::Any
        } else if self.mode(1002)? {
            MouseTracking::Button
        } else if self.mode(1000)? {
            MouseTracking::Normal
        } else if self.mode(9)? {
            MouseTracking::X10
        } else {
            MouseTracking::Off
        };
        Ok(Modes {
            alt_screen: screen == Some(ffi::SCREEN_ALTERNATE),
            app_cursor: self.mode(1)?,
            bracketed_paste: self.mode(2004)?,
            focus_events: self.mode(1004)?,
            mouse_tracking,
            alternate_scroll: self.mode(1007)?,
            sync_output: self.mode(scan::SYNC_OUTPUT)?,
            grapheme_cluster: self.mode(scan::GRAPHEME_CLUSTER)?,
            color_scheme_reports: self.mode(2031)?,
            in_band_size_reports: self.mode(2048)?,
            win32_input: self.win32_input,
            // Los cinco flags del protocolo; la biblioteca no da otros.
            kitty_keyboard: KittyKeyboardFlags::from_bits(kitty.unwrap_or(0) & 0x1f),
        })
    }

    /// Cuántas filas se deja subir al historial en un trozo de `feed`, con las
    /// columnas de ahora.
    fn max_rows(&self) -> usize {
        max_rows_per_piece(history_limits(self.options, self.size.cols()).kept)
    }

    /// Da `bytes` a la biblioteca en trozos (ver [`MAX_CHUNK`]) y, tras cada
    /// trozo, pone al día lo que depende de él. Tras el último aplica
    /// `found`, lo que el lector encontró justo al final de `bytes`.
    /// `repeated` son los caracteres que añaden las repeticiones que hay en
    /// `bytes`.
    fn write(&mut self, bytes: &[u8], repeated: usize, found: Option<Found>) -> tg_vt::Result<()> {
        if bytes.is_empty() {
            return self.after_segment(found);
        }
        let repeated = repeat_rows(repeated, self.size.cols());
        let max_rows = self.max_rows().saturating_sub(repeated).max(1);
        let mut rest = bytes;
        while !rest.is_empty() {
            let (chunk, after) = rest.split_at(piece_len(rest, max_rows));
            rest = after;
            self.vt_write(chunk);
            self.after_segment(if rest.is_empty() { found } else { None })?;
        }
        Ok(())
    }

    /// Da `bytes` a la biblioteca, sin más.
    fn vt_write(&mut self, bytes: &[u8]) {
        // SAFETY: la terminal está viva y `bytes` vale durante la llamada.
        // Los callbacks que se disparen dentro solo tocan el `Sink`, y el
        // backend no tiene ningún préstamo de él.
        unsafe {
            ffi::ghostty_terminal_vt_write(self.terminal.raw(), bytes.as_ptr(), bytes.len());
        }
    }

    /// Lo que se hace tras dar un trozo a la biblioteca.
    fn after_segment(&mut self, found: Option<Found>) -> tg_vt::Result<()> {
        self.take_callback_failure("alimentar el terminal")?;
        // La retención, en el orden en que la abrió y la cerró la biblioteca.
        let holds = std::mem::take(&mut self.sink.get().holds);
        for held in holds {
            if held {
                self.sync.open();
            } else {
                self.sync.close();
            }
        }
        match found {
            Some(Found::DecMode {
                mode: scan::WIN32_INPUT,
                set,
            }) => self.win32_input = set,
            // Tras vencer un plazo, la biblioteca cree que la retención sigue
            // abierta y no avisa de otro `ESC[?2026h`: lo abre el backend.
            Some(Found::DecMode {
                mode: scan::SYNC_OUTPUT,
                set: true,
            }) => self.sync.open(),
            Some(Found::DecMode {
                mode: scan::GRAPHEME_CLUSTER,
                ..
            })
            | Some(Found::SoftReset)
            | Some(Found::RestoreModes) => self.fresh_render = true,
            Some(Found::FullReset) => {
                self.win32_input = false;
                self.fresh_render = true;
                if self.has_colors {
                    self.vt_write(RESET_COLORS);
                }
            }
            // Los tres últimos los trata `feed_inner`.
            Some(
                Found::DecMode { .. }
                | Found::PromptMark
                | Found::ClearHistory
                | Found::ScrollUp
                | Found::Repeat { .. }
                | Found::AllowColumns
                | Found::ResentMode { .. },
            )
            | None => {}
        }
        if !self.mode(scan::SYNC_OUTPUT)? {
            self.sync.close();
        }
        self.numbering.update(&self.terminal, self.size)?;
        self.collect_events();
        Ok(())
    }

    /// Pasa los eventos del `Sink` a la cola del backend, con la línea de
    /// cada marca de prompt.
    fn collect_events(&mut self) {
        let pending = std::mem::take(&mut self.sink.get().events);
        for event in pending {
            match event {
                Pending::Event(event) => self.events.push(event),
                Pending::Prompt(prompt) => {
                    let line = if prompt.alternate {
                        self.numbering.top_line()
                    } else {
                        self.numbering.first().saturating_add(prompt.scrollback)
                    }
                    .saturating_add(u64::from(prompt.cursor_y));
                    self.events.push(TermEvent::Prompt {
                        mark: prompt.mark,
                        line,
                    });
                }
            }
        }
    }

    fn feed_inner(&mut self, bytes: &[u8]) -> tg_vt::Result<()> {
        let mut hits = std::mem::take(&mut self.hits);
        hits.clear();
        self.scanner.scan(bytes, &mut hits);
        let max_rows = self.max_rows();
        let mut position = 0;
        // Los caracteres que añaden las repeticiones que hay desde
        // `position`.
        let mut repeated = 0;
        let mut result = Ok(());
        for hit in &hits {
            let end = hit.end.max(position);
            let mut aside = hit.found.updates_numbering_before();
            if let Found::Repeat { count } = hit.found {
                // Las que caben en medio trozo van con lo que tienen al lado,
                // que es lo normal en un programa que las usa para dibujar.
                // Si una empieza al final de una fila puede bajar otra más:
                // la cuenta `piece_len`, por su `ESC`.
                let total = repeated + usize::from(count);
                if repeat_rows(total, self.size.cols()) <= max_rows / 2 {
                    repeated = total;
                    continue;
                }
                aside = true;
            }
            // Lo que cambia de pantalla o suelta filas se da aparte, con la
            // numeración al día justo antes de su último byte: los controles
            // que van dentro de la secuencia, como un salto de línea, ya han
            // hecho su efecto, y la biblioteca guarda la secuencia a medias.
            let before = end.saturating_sub(1);
            if aside && before > position {
                let bytes = bytes.get(position..before).unwrap_or_default();
                result = self.write(bytes, repeated, None);
                if result.is_err() {
                    break;
                }
                position = before;
                repeated = 0;
            }
            let last = bytes.get(position..end).unwrap_or_default();
            result = match hit.found {
                // La biblioteca tiene la secuencia sin su último byte, que no
                // se le da: con el modo 40 encendido, el programa podría
                // cambiar las columnas (DECCOLM), y el tamaño lo decide quien
                // lleva el backend, que se lo dice también al pseudoterminal.
                // Se cancela entera, porque `CSI ? 40 ; 3 h` las cambia ella
                // sola, y los demás modos que llevaba se mandan otra vez.
                Found::AllowColumns => self.write(CANCEL, 0, None),
                Found::ResentMode { mode } => self.write(
                    format!("\x1b[?{mode}h").as_bytes(),
                    0,
                    Some(Found::DecMode { mode, set: true }),
                ),
                Found::Repeat { count } => self.write_repeat(last, count, max_rows),
                found => self.write(last, repeated, Some(found)),
            };
            if result.is_err() {
                break;
            }
            position = end;
            repeated = 0;
        }
        if result.is_ok() {
            result = self.write(bytes.get(position..).unwrap_or_default(), repeated, None);
        }
        self.hits = hits;
        result
    }

    /// Da a la biblioteca `last`, el último byte de `CSI count b`, en su
    /// propio trozo. Si puede bajar más de `max_rows` filas, le da en su lugar
    /// varias repeticiones más cortas, que suman `count`, con la numeración al
    /// día entre una y otra: el `ESC` de la primera cancela la que tenía sin su
    /// último byte.
    ///
    /// Da lo mismo que una sola: la biblioteca escribe el carácter `count`
    /// veces, igual que si llegara en el texto, y entre una secuencia y la
    /// siguiente guarda cuál fue el último y el salto de fila pendiente
    /// (medido, y un test lo compara).
    fn write_repeat(&mut self, last: &[u8], count: u16, max_rows: usize) -> tg_vt::Result<()> {
        let cols = self.size.cols();
        let mut left = usize::from(count);
        if repeat_rows(left, cols) <= max_rows {
            return self.write(last, 0, None);
        }
        let most = max_rows.saturating_mul(repeats_per_row(cols));
        while left > 0 {
            let now = left.min(most);
            self.write(format!("\x1b[{now}b").as_bytes(), 0, None)?;
            left -= now;
        }
        Ok(())
    }

    /// Mueve la vista de la biblioteca, que es de donde lee el estado de
    /// render.
    fn scroll_viewport(&self, to: ffi::ScrollViewport) -> tg_vt::Result<()> {
        // SAFETY: la terminal está viva; la estructura es de las que dice la
        // cabecera, con el miembro de la unión que pide su etiqueta.
        let code = unsafe { ffi::ghostty_terminal_scroll_viewport(self.terminal.raw(), to) };
        check(code, "mover la pantalla por el historial")
    }

    /// Lee el estado de render y devuelve el fotograma.
    ///
    /// La vista de la biblioteca está siempre abajo, salvo aquí: si el usuario
    /// la ha subido, se sube antes de leer y se baja después. Dónde está lo
    /// lleva `numbering`, con la numeración del trait. Así, lo demás que mira
    /// la biblioteca (el tamaño, las consultas, el ratón) es igual con la
    /// vista subida que sin subir, y quien no la sube no hace ninguna llamada
    /// de más.
    fn take_snapshot(&mut self, kind: SnapshotKind) -> tg_vt::Result<Frame> {
        let size = self.size;
        let same_size = self
            .delivered
            .as_ref()
            .is_some_and(|delivered| delivered.size == size);
        if self.sync.is_held()
            && same_size
            && let Some(delivered) = &self.delivered
        {
            let mut frame = Frame {
                rows: Vec::new(),
                ..delivered.clone_without_rows()
            };
            frame.modes = self.modes()?;
            frame.sync_held = true;
            if kind == SnapshotKind::Full {
                frame.full = true;
                frame.rows.clone_from(&delivered.rows);
            } else {
                frame.full = false;
            }
            return Ok(frame);
        }

        let mut base = match self.delivered.take() {
            Some(delivered) if delivered.size == size => delivered,
            _ => Frame::blank(size),
        };
        let scrolled_to = self.numbering.scrolled_to();
        if let Some(line) = scrolled_to {
            let row = usize::try_from(line - self.numbering.first()).unwrap_or(usize::MAX);
            self.scroll_viewport(ffi::ScrollViewport::row(row))?;
        }
        let mut changed = vec![!same_size; usize::from(size.rows())];
        // La red contra el fotograma atrasado (nota 0004, «Decisiones
        // (2026-12-17)», punto 2): con el modo 2027 apagado, o si cambió
        // desde el fotograma anterior, se lee de un estado de render nuevo.
        let fresh = self.fresh_render || !self.mode(scan::GRAPHEME_CLUSTER)?;
        self.read_screen(&mut base, &mut changed, fresh, !same_size || fresh)?;
        if !fresh && self.has_stale_edge(&base)? {
            // El estado de render guardado la enseñaría vieja: se vuelve a leer
            // todo de uno nuevo.
            self.read_screen(&mut base, &mut changed, true, true)?;
        }

        base.cursor = render::read_cursor(&self.render, &self.terminal, size.cols(), size.rows())?;
        if scrolled_to.is_some() {
            // La biblioteca deja una referencia suya en la última fila en la
            // que estuvo la vista, y ahí se queda: si esa fila vuelve a la
            // pantalla y se borra, no la quita al encoger. Se deja en lo más
            // alto del historial, que es la que menos veces vuelve. Con la fila
            // 0 no se mueve (medido).
            self.scroll_viewport(ffi::ScrollViewport::row(1))?;
            self.scroll_viewport(ffi::ScrollViewport::BOTTOM)?;
        }
        base.modes = self.modes()?;
        base.sync_held = self.sync.is_held();
        base.title.clone_from(&self.sink.get_ref().title);
        base.top_line = scrolled_to.unwrap_or(self.numbering.top_line());
        base.lines = self.numbering.bounds(size.rows());
        base.full = true;

        let frame = if kind == SnapshotKind::Full || !same_size {
            base.clone()
        } else {
            let mut partial = base.clone_without_rows();
            partial.full = false;
            partial.rows = base
                .rows
                .iter()
                .zip(&changed)
                .filter(|(_, changed)| **changed)
                .map(|(row, _)| row.clone())
                .collect();
            partial
        };
        self.delivered = Some(base);
        Ok(frame)
    }

    /// Pone al día el estado de render (uno nuevo si `fresh`) y copia en
    /// `base` las filas que cambiaron, apuntándolas en `changed`. Lee todas
    /// si `all`, y si no, las que la biblioteca marca como cambiadas.
    fn read_screen(
        &mut self,
        base: &mut Frame,
        changed: &mut [bool],
        fresh: bool,
        all: bool,
    ) -> tg_vt::Result<()> {
        if fresh {
            self.render = RenderStateHandle::new()?;
            self.fresh_render = false;
        }
        // SAFETY: el estado de render y la terminal están vivos.
        let code =
            unsafe { ffi::ghostty_render_state_update(self.render.raw(), self.terminal.raw()) };
        check(code, "poner al día el estado de render")?;
        render::read_rows(
            &self.render,
            &self.rows_iter,
            &self.cells,
            &self.terminal,
            self.size.cols(),
            all,
            |row| {
                let y = usize::from(row.y);
                if let Some(slot) = base.rows.get_mut(y)
                    && *slot != row
                {
                    *slot = row;
                    if let Some(flag) = changed.get_mut(y) {
                        *flag = true;
                    }
                }
            },
        )?;
        // SAFETY: el estado de render está vivo.
        let code = unsafe { ffi::ghostty_render_state_clean(self.render.raw()) };
        check(code, "marcar el estado de render como leído")
    }

    /// Si el final de alguna fila de `base` ya no es el que tiene el terminal.
    ///
    /// Es lo único de una fila que la biblioteca cambia sin marcarla, con el modo
    /// 2027 encendido (medido comparando cada fotograma parcial con uno leído
    /// entero; nota 0004, «Decisiones (2026-12-27), lo que enseñaron los trabajos
    /// nocturnos»), y siempre quitándolo:
    ///
    /// - que siga en la de abajo: `CSI J` y `CSI 1 J` se lo quitan también a las que
    ///   ya estaban en blanco;
    /// - el hueco de un carácter ancho que pasó abajo
    ///   ([`CellWidth::SpacerHead`]): se va al pisar ese carácter. Una fila que acaba
    ///   en él sigue siempre en la de abajo (medido igual).
    ///
    /// Se le pregunta al terminal, y no al estado de render, que copia solo las
    /// filas marcadas; y solo por las filas que siguen en la de abajo. No depende de
    /// qué secuencia lo quitó.
    fn has_stale_edge(&self, base: &Frame) -> tg_vt::Result<bool> {
        let last = self.size.cols() - 1;
        for row in base.rows.iter().filter(|row| row.wrapped) {
            let edge = self.grid_ref(
                ffi::POINT_TAG_VIEWPORT,
                last,
                u32::from(row.y),
                "buscar el final de una fila",
            )?;
            if !row_flag(&edge, ffi::ROW_DATA_WRAP)?
                || (ends_in_spacer_head(row) && !is_spacer_head(&edge)?)
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Una referencia a la celda `(x, y)`, con `y` desde donde dice `tag`: la
    /// fila más antigua, historial incluido, o la de arriba de la pantalla. Vale
    /// hasta el siguiente cambio de la terminal.
    fn grid_ref(&self, tag: i32, x: u16, y: u32, operation: &str) -> tg_vt::Result<ffi::GridRef> {
        let mut grid_ref = ffi::GridRef::ZERO;
        // SAFETY: la terminal está viva y la salida es una `GhosttyGridRef`.
        let code = unsafe {
            ffi::ghostty_terminal_grid_ref(
                self.terminal.raw(),
                ffi::Point::new(tag, x, y),
                &mut grid_ref,
            )
        };
        check(code, operation)?;
        Ok(grid_ref)
    }

    /// Una referencia a una celda que existe, historial incluido.
    fn cell_ref(&self, pos: CellPos, operation: &str) -> tg_vt::Result<ffi::GridRef> {
        // Desde qué fila se cuenta y qué línea es. La alternativa se cuenta desde
        // la de arriba: no tiene historial que enseñar, pero la biblioteca sí
        // guarda filas suyas por encima tras un `CSI 22 J` (medido).
        let (tag, origin) = if self.numbering.alternate() {
            (ffi::POINT_TAG_ACTIVE, self.numbering.top_line())
        } else {
            (ffi::POINT_TAG_SCREEN, self.numbering.first())
        };
        let row = u32::try_from(pos.line.saturating_sub(origin)).unwrap_or(u32::MAX);
        self.grid_ref(tag, pos.col, row, operation)
    }

    /// El texto entre dos celdas.
    ///
    /// Dos filas son de la misma línea si lo dicen las dos: la de arriba, que
    /// sigue, y la de abajo, que continúa. La biblioteca hace caso de una para
    /// el salto de línea y de la otra para los espacios que sobran en la de
    /// arriba. Pueden no estar de acuerdo, porque una región de desplazamiento
    /// se lleva una sola mitad o porque se ha borrado una fila. Donde no lo
    /// están se corta, y cada parte se saca por separado.
    fn text_inner(&self, span: TextSpan) -> tg_vt::Result<String> {
        let Some(TextSpan { from, to }) = span.clamp_to(self.line_bounds(), self.size.cols())
        else {
            return Ok(String::new());
        };
        let last = self.size.cols() - 1;
        let mut out = String::new();
        // Los saltos de línea que van delante de lo siguiente que se escriba.
        let mut breaks = 0;
        let mut start = from;
        // Los que hay en la parte que empieza en `start`.
        let mut inside = 0;
        let row = |line| self.cell_ref(CellPos::new(line, last), "buscar una fila del texto");
        let mut goes_on = row_flag(&row(from.line)?, ffi::ROW_DATA_WRAP)?;
        for line in from.line..to.line {
            let below = row(line + 1)?;
            let continues = row_flag(&below, ffi::ROW_DATA_WRAP_CONTINUATION)?;
            let first = if line == from.line { from.col } else { 0 };
            let is_joined = goes_on && continues && !self.is_blank(line, first..=last)?;
            inside += usize::from(!is_joined);
            if !is_joined && (goes_on || continues) {
                let part = self.joined_text(start, CellPos::new(line, last))?;
                append(&mut out, &mut breaks, &part, inside);
                start = CellPos::new(line + 1, 0);
                inside = 0;
            }
            goes_on = row_flag(&below, ffi::ROW_DATA_WRAP)?;
        }
        append(&mut out, &mut breaks, &self.joined_text(start, to)?, 0);
        Ok(out)
    }

    /// Si la biblioteca da por vacías esas celdas de una fila. Los espacios
    /// escritos sí son texto.
    fn is_blank(&self, line: u64, cols: RangeInclusive<u16>) -> tg_vt::Result<bool> {
        let first = *cols.start();
        for col in cols.rev() {
            let cell = raw_cell(&self.cell_ref(CellPos::new(line, col), "buscar una celda")?)?;
            let wide: i32 = cell_get(cell, ffi::CELL_DATA_WIDE, "leer la anchura de una celda")?;
            let has_text = match wide {
                // La segunda mitad de un carácter.
                ffi::CELL_WIDE_SPACER_TAIL => true,
                // Si solo se pide el hueco, el texto empieza en la fila que
                // sigue.
                ffi::CELL_WIDE_SPACER_HEAD => col == first,
                _ => cell_get(
                    cell,
                    ffi::CELL_DATA_HAS_TEXT,
                    "leer si hay algo en una celda",
                )?,
            };
            if has_text {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// El texto entre dos celdas, tal como lo junta la biblioteca.
    fn joined_text(&self, from: CellPos, mut to: CellPos) -> tg_vt::Result<String> {
        let start = self.cell_ref(from, "buscar el principio del texto")?;
        let mut end = self.cell_ref(to, "buscar el final del texto")?;
        // Si en la última columna no cupo un carácter ancho, queda un hueco y
        // el carácter pasa a la fila siguiente. Una selección que acaba en el
        // hueco se lo lleva, aunque esa fila no se haya pedido
        // (`src/terminal/formatter.zig` de Ghostty; la cabecera no lo dice):
        // se acaba en la columna de antes, y del hueco no hay nada que sacar.
        if to.col > 0 && is_spacer_head(&end)? {
            if from == to {
                return Ok(String::new());
            }
            to.col -= 1;
            end = self.cell_ref(to, "buscar el final del texto")?;
        }
        let selection = ffi::Selection {
            start,
            end,
            rectangle: false,
        };
        let formatter = FormatterHandle::new(&self.terminal)?;
        let unwrap = true;
        // SAFETY: el formateador está vivo; los valores son de los tipos que
        // dice la cabecera y la biblioteca los copia.
        unsafe {
            check(
                ffi::ghostty_formatter_set(
                    formatter.raw(),
                    ffi::FORMATTER_OPT_UNWRAP,
                    ptr::from_ref(&unwrap).cast(),
                ),
                "pedir las líneas partidas enteras",
            )?;
            check(
                ffi::ghostty_formatter_set(
                    formatter.raw(),
                    ffi::FORMATTER_OPT_SELECTION,
                    ptr::from_ref(&selection).cast(),
                ),
                "elegir el texto",
            )?;
        }
        let mut buffer = vec![0u8; 16 * 1024];
        loop {
            let mut written = 0usize;
            // SAFETY: el búfer tiene el tamaño que se declara.
            let code = unsafe {
                ffi::ghostty_formatter_format_buf(
                    formatter.raw(),
                    buffer.as_mut_ptr(),
                    buffer.len(),
                    &mut written,
                )
            };
            if code == ffi::OUT_OF_SPACE && written > buffer.len() {
                buffer.resize(written, 0);
                continue;
            }
            check(code, "sacar el texto")?;
            buffer.truncate(written);
            return Ok(String::from_utf8_lossy(&buffer).into_owned());
        }
    }
}

/// Si la celda de `grid_ref` es el hueco que queda en la última columna cuando
/// no cabe en ella un carácter ancho, que pasa a la fila siguiente.
fn is_spacer_head(grid_ref: &ffi::GridRef) -> tg_vt::Result<bool> {
    let cell = raw_cell(grid_ref)?;
    let wide: i32 = cell_get(cell, ffi::CELL_DATA_WIDE, "leer la anchura de una celda")?;
    Ok(wide == ffi::CELL_WIDE_SPACER_HEAD)
}

fn raw_cell(grid_ref: &ffi::GridRef) -> tg_vt::Result<ffi::RawCell> {
    let mut cell: ffi::RawCell = 0;
    // SAFETY: la referencia se acaba de sacar, sin tocar la terminal desde
    // entonces, y la salida es una `GhosttyCell`.
    let code = unsafe { ffi::ghostty_grid_ref_cell(grid_ref, &mut cell) };
    check(code, "leer una celda")?;
    Ok(cell)
}

/// Un dato de sí o no de la fila de una celda.
fn row_flag(grid_ref: &ffi::GridRef, data: i32) -> tg_vt::Result<bool> {
    let mut row: ffi::RawRow = 0;
    // SAFETY: la referencia se acaba de sacar, sin tocar la terminal desde
    // entonces, y la salida es una `GhosttyRow`.
    let code = unsafe { ffi::ghostty_grid_ref_row(grid_ref, &mut row) };
    check(code, "leer una fila")?;
    row_get(row, data, "leer si una fila es parte de una línea partida")
}

/// Pone `part`, que tiene `inside` saltos de línea contando el de detrás,
/// después de los `breaks` que faltaban. La biblioteca no escribe los del final
/// si no hay nada después: esos quedan en `breaks`.
fn append(out: &mut String, breaks: &mut usize, part: &str, inside: usize) {
    if part.is_empty() {
        *breaks += inside;
        return;
    }
    out.extend(std::iter::repeat_n('\n', *breaks));
    out.push_str(part);
    *breaks = inside.saturating_sub(part.matches('\n').count());
}

/// Un fotograma sin sus filas, para no copiarlas cuando no hacen falta.
trait WithoutRows {
    fn clone_without_rows(&self) -> Frame;
}

impl WithoutRows for Frame {
    fn clone_without_rows(&self) -> Frame {
        Frame {
            size: self.size,
            full: self.full,
            rows: Vec::new(),
            cursor: self.cursor,
            modes: self.modes,
            sync_held: self.sync_held,
            title: self.title.clone(),
            top_line: self.top_line,
            lines: self.lines,
        }
    }
}

impl TerminalBackend for GhosttyBackend {
    fn feed(&mut self, bytes: &[u8], replies: &mut Vec<u8>) -> tg_vt::Result<()> {
        self.ensure_healthy()?;
        let result = self.feed_inner(bytes);
        // Las respuestas salen aunque algo haya fallado después: ya las
        // escribió la biblioteca.
        replies.append(&mut self.sink.get().replies);
        self.fail(result)
    }

    fn resize(&mut self, size: GridSize, cell_px: CellPixels) -> tg_vt::Result<()> {
        self.ensure_healthy()?;
        self.sink.get().cell_px = Some((u32::from(cell_px.width()), u32::from(cell_px.height())));
        if size == self.size {
            return Ok(());
        }
        let result = self.resize_inner(size, cell_px);
        // Lo que la biblioteca escribe al cambiar de tamaño (el aviso del modo
        // 2048) lo escribe quien llama a `resize`: se descarta. Antes de la
        // llamada no había nada pendiente, porque cada `feed` se lleva sus
        // respuestas.
        self.sink.get().replies.clear();
        self.fail(result)
    }

    fn snapshot(&mut self, kind: SnapshotKind) -> tg_vt::Result<Frame> {
        self.ensure_healthy()?;
        let result = self.take_snapshot(kind);
        self.fail(result)
    }

    /// Mueve la vista, como dice el trait.
    ///
    /// Un límite de la biblioteca: al rehacer las filas a otras columnas quita
    /// una en blanco que sigue a otra partida, salvo si la señala una
    /// referencia, y la fila de arriba de la vista tiene una mientras está
    /// subida. Quien la mira en ese momento puede conservar entonces una fila
    /// en blanco más que quien no (medido con entrada aleatoria). Al volver
    /// abajo ya no pasa, salvo si es la segunda más antigua (ver
    /// `take_snapshot`).
    fn scroll(&mut self, to: Scroll) -> tg_vt::Result<()> {
        self.ensure_healthy()?;
        let result = self.numbering.scroll(&self.terminal, to);
        self.fail(result)
    }

    fn encode_input(&mut self, ev: &InputEvent, out: &mut Vec<u8>) -> tg_vt::Result<()> {
        self.ensure_healthy()?;
        match ev {
            InputEvent::Key(event) => {
                let modes = self.modes()?;
                self.encoders
                    .key(&self.terminal, &modes, self.input, event, out)
            }
            InputEvent::Mouse(event) => {
                let modes = self.modes()?;
                let cell_px = self.sink.get_ref().cell_px.unwrap_or((1, 1));
                self.encoders.mouse(
                    &self.terminal,
                    &modes,
                    (self.size.cols(), self.size.rows()),
                    cell_px,
                    event,
                    out,
                )
            }
            InputEvent::Paste(text) => input::paste(text, self.mode(2004)?, out),
            InputEvent::Focus(gained) => {
                if self.mode(1004)? {
                    input::focus(*gained, out)
                } else {
                    Ok(())
                }
            }
        }
    }

    fn drain_events(&mut self) -> Vec<TermEvent> {
        std::mem::take(&mut self.events)
    }

    fn next_deadline(&self) -> Option<Instant> {
        self.sync.deadline()
    }

    fn tick(&mut self, now: Instant) {
        self.sync.tick(now);
    }

    fn set_color_scheme(&mut self, scheme: ColorScheme) -> tg_vt::Result<()> {
        self.ensure_healthy()?;
        self.sink.get().scheme = match scheme {
            ColorScheme::Light => ffi::COLOR_SCHEME_LIGHT,
            ColorScheme::Dark => ffi::COLOR_SCHEME_DARK,
        };
        Ok(())
    }

    /// Si la biblioteca rechaza uno, devuelve el error: los anteriores ya
    /// están puestos y el terminal sigue valiendo, así que se puede volver a
    /// llamar. No se ha visto que rechace ninguno.
    fn set_default_colors(&mut self, colors: &TerminalColors) -> tg_vt::Result<()> {
        self.ensure_healthy()?;
        let [foreground, background, cursor] =
            [colors.foreground, colors.background, colors.cursor].map(library_color);
        let palette = colors.palette.colors().map(library_color);
        let values: [(i32, *const c_void, &str); 4] = [
            (
                ffi::OPT_COLOR_FOREGROUND,
                ptr::from_ref(&foreground).cast(),
                "poner el color del texto",
            ),
            (
                ffi::OPT_COLOR_BACKGROUND,
                ptr::from_ref(&background).cast(),
                "poner el color del fondo",
            ),
            (
                ffi::OPT_COLOR_CURSOR,
                ptr::from_ref(&cursor).cast(),
                "poner el color del cursor",
            ),
            (
                ffi::OPT_COLOR_PALETTE,
                palette.as_ptr().cast(),
                "poner la paleta",
            ),
        ];
        for (option, value, what) in values {
            // SAFETY: cada valor es del tipo que la cabecera documenta para su
            // opción, un `GhosttyColorRgb` o, para la paleta, 256 seguidos, y
            // vive hasta el final de esta función; la biblioteca los copia.
            unsafe { set_option(&self.terminal, option, value, what)? };
        }
        self.has_colors = true;
        Ok(())
    }

    fn line_bounds(&self) -> LineBounds {
        self.numbering.bounds(self.size.rows())
    }

    /// El texto de las líneas de `range`, como dice el trait.
    ///
    /// Una línea larga partida en varias filas sale seguida, sin `\n` entre
    /// ellas, si se piden todas. De la última fila que se pide no salen los
    /// espacios del final. Las filas con las que acabe el rango no salen si no
    /// hay nada escrito en ellas; una con espacios escritos se ve igual de
    /// vacía, pero deja su salto de línea (medido). Un carácter ancho que no
    /// cabe en la última columna sale con la fila a la que pasa, no con la
    /// anterior.
    ///
    /// Así, juntar el texto de dos rangos seguidos da los mismos caracteres
    /// que pedirlos de una vez, sin que falte ni se repita ninguno, pero no
    /// siempre los mismos espacios y saltos de línea: entre los dos faltan los
    /// del final del primero, y nada dice si la línea seguía (medido).
    fn scrollback_text(&self, range: LineRange) -> String {
        // El trait no deja devolver un error aquí: un fallo da el texto vacío.
        let Some(last) = range.end.checked_sub(1).filter(|_| !range.is_empty()) else {
            return String::new();
        };
        let (from, to) = (CellPos::new(range.start, 0), CellPos::new(last, u16::MAX));
        self.text_inner(TextSpan::new(from, to)).unwrap_or_default()
    }

    fn text(&self, span: TextSpan) -> tg_vt::Result<String> {
        self.ensure_healthy()?;
        self.text_inner(span)
    }
}

#[cfg(test)]
impl GhosttyBackend {
    /// El `Sink`, para los tests que miden qué entrega la biblioteca.
    pub(crate) fn sink_for_tests(&mut self) -> &mut Sink {
        self.sink.get()
    }
}

#[cfg(test)]
mod tests {
    //! Lo que el backend hace con lo que entrega la biblioteca, medido en
    //! P9, y lo que no se ve desde fuera del crate.

    use tg_vt::{
        ColorScheme, InputConfig, Palette, Rgb, TermEvent, TerminalBackend, TerminalColors,
        TerminalOptions,
    };

    use super::*;

    const OPTIONS: TerminalOptions = TerminalOptions {
        scrollback_lines: 10_000,
        scrollback_max_bytes: None,
        grapheme_clustering: true,
        resize_pulls_scrollback: false,
        kitty_image_storage_limit: 0,
    };

    fn backend() -> GhosttyBackend {
        let size = GridSize::new(20, 3).unwrap();
        let mut backend = GhosttyBackend::new(size, OPTIONS, InputConfig::ALL).unwrap();
        backend
            .resize(size, CellPixels::new(8, 16).unwrap())
            .unwrap();
        backend
    }

    fn feed(backend: &mut GhosttyBackend, bytes: &[u8]) -> Vec<u8> {
        let mut replies = Vec::new();
        backend.feed(bytes, &mut replies).unwrap();
        replies
    }

    #[test]
    fn la_biblioteca_enlazada_es_la_version_fijada() {
        assert_eq!(GHOSTTY_VERSION, "1.0.2");
        check_version().unwrap();
    }

    #[test]
    fn un_panico_en_un_callback_no_cruza_la_frontera_y_deja_el_backend_en_error() {
        let mut backend = backend();
        backend.sink_for_tests().panic_on_bell = true;
        let mut replies = Vec::new();
        let error = backend.feed(b"a\x07b", &mut replies).unwrap_err();
        assert!(error.to_string().contains("pánico"), "{error}");
        // El error se queda: el estado de la terminal ya no es de fiar.
        backend.sink_for_tests().panic_on_bell = false;
        assert!(backend.feed(b"c", &mut replies).is_err());
        assert!(backend.snapshot(SnapshotKind::Full).is_err());
        assert!(backend.scroll(Scroll::Bottom).is_err());
        let cell = CellPos::new(0, 0);
        assert!(backend.text(TextSpan::new(cell, cell)).is_err());
        assert!(
            backend
                .set_default_colors(&theme(ColorScheme::Dark))
                .is_err()
        );
    }

    #[test]
    fn un_error_al_leer_dentro_de_un_callback_deja_el_backend_en_error() {
        // Los cuatro callbacks que leen de la terminal: título, directorio,
        // marca de prompt y consulta de tamaño en píxeles.
        for (bytes, what) in [
            (&b"\x1b]2;hola\x07"[..], "leer el título"),
            (b"\x1b]7;file://h/tmp\x07", "leer el directorio"),
            (b"\x1b]133;A\x07", "leer la fila del cursor"),
            (b"\x1b[14t", "leer las columnas"),
        ] {
            let mut backend = backend();
            backend.sink_for_tests().break_reads = true;
            let mut replies = Vec::new();
            let error = backend.feed(bytes, &mut replies).unwrap_err();
            assert!(error.detail().contains(what), "{error}");
            assert!(error.detail().contains("GHOSTTY_INVALID_VALUE"), "{error}");
            // El error se queda, como el de un pánico.
            backend.sink_for_tests().break_reads = false;
            assert!(backend.feed(b"c", &mut replies).is_err());
            assert!(backend.snapshot(SnapshotKind::Full).is_err());
        }
    }

    #[test]
    fn una_secuencia_desconocida_llega_entera_hasta_2048_bytes() {
        // `UNKNOWN_MAX_BYTES`: lo que pasa de ahí llega cortado. Medido en P9:
        // un APC de más de 1 MiB (`APC_MAX_BYTES`) también llega, cortado
        // igual; el límite de APC no se ve desde aquí. Los tamaños van
        // escritos a mano para que el test no repita las constantes.
        for (len, kept) in [
            (100, 100),
            (2048, 2048),
            (2049, 2048),
            ((1 << 20) + 1, 2048),
        ] {
            let mut backend = backend();
            let mut bytes = b"\x1b_".to_vec();
            bytes.extend(std::iter::repeat_n(b'x', len));
            bytes.extend_from_slice(b"\x1b\\");
            feed(&mut backend, &bytes);
            let unknown = std::mem::take(&mut backend.sink_for_tests().unknown);
            let lens: Vec<(i32, usize)> = unknown
                .iter()
                .map(|(tag, content)| (*tag, content.len()))
                .collect();
            assert_eq!(lens, [(ffi::UNKNOWN_SEQUENCE_APC, kept)], "APC de {len}");
        }
    }

    #[test]
    fn el_limite_de_las_escrituras_en_el_portapapeles_llega_a_la_biblioteca() {
        // Sin el callback del portapapeles, una escritura de OSC 5522 no se
        // ve desde fuera: se comprueba el límite que guarda la biblioteca.
        let backend = backend();
        // SAFETY: la terminal está viva y el dato es un `size_t`.
        let limit = unsafe {
            terminal_get::<usize>(
                backend.terminal.raw(),
                ffi::DATA_CLIPBOARD_WRITE_MAX_BYTES,
                "leer el límite del portapapeles",
            )
        };
        assert_eq!(limit.unwrap(), Some(100 * 1024));
    }

    #[test]
    fn el_callback_de_secuencias_desconocidas_lee_el_brazo_de_su_etiqueta() {
        let mut backend = backend();
        feed(&mut backend, b"\x1b]7400;abc\x07");
        let unknown = std::mem::take(&mut backend.sink_for_tests().unknown);
        assert_eq!(unknown, [(ffi::UNKNOWN_SEQUENCE_OSC, b"7400;abc".to_vec())]);
    }

    #[test]
    fn libghostty_se_traga_osc_99_sin_entregarlo() {
        // Medido en P9: OSC 99 no sale como aviso ni llega al callback de
        // secuencias desconocidas. Es el fallo conocido `osc99` del corpus.
        let mut backend = backend();
        feed(&mut backend, b"\x1b]99;;Hola\x1b\\");
        assert!(backend.sink_for_tests().unknown.is_empty());
        assert!(backend.drain_events().is_empty());
        // OSC 9 y OSC 777 sí salen.
        feed(&mut backend, b"\x1b]9;aviso\x07\x1b]777;notify;T;B\x07");
        assert_eq!(
            backend.drain_events(),
            [
                TermEvent::Notification {
                    title: String::new(),
                    body: "aviso".to_owned()
                },
                TermEvent::Notification {
                    title: "T".to_owned(),
                    body: "B".to_owned()
                },
            ]
        );
    }

    /// Lo que contesta el backend antes de la primera llamada a
    /// `set_default_colors`, que es lo que contesta la biblioteca sin las
    /// opciones de color (nota 0007, M1): nada a OSC 10, 11 y 12, y la
    /// paleta de serie de la biblioteca a OSC 4.
    #[test]
    fn sin_colores_puestos_no_contesta_a_osc_10_ni_11() {
        let mut backend = backend();
        for query in ["10", "11", "12"] {
            for end in ["\x07", "\x1b\\"] {
                let query = format!("\x1b]{query};?{end}");
                assert!(feed(&mut backend, query.as_bytes()).is_empty(), "{query:?}");
            }
        }
        assert_eq!(
            feed(&mut backend, b"\x1b]4;1;?\x07"),
            b"\x1b]4;1;rgb:cccc/6666/6666\x07"
        );
    }

    /// Un color escrito `0xRRGGBB`, como en `docs/identidad-visual.md`.
    fn hex(color: u32) -> Rgb {
        let [_, r, g, b] = color.to_be_bytes();
        Rgb::new(r, g, b)
    }

    /// Los colores del tema de Termigod en el modo oscuro y en el claro:
    /// `docs/identidad-visual.md`, «Decisiones (2026-12-18)», punto 4 (líneas
    /// 252 a 277), con el cubo y los grises de xterm del 16 al 255, que es lo
    /// que propone la nota 0007 (punto 2) mientras no exista el tema.
    fn theme(scheme: ColorScheme) -> TerminalColors {
        let (background, foreground, ansi) = match scheme {
            ColorScheme::Dark => (
                0x0A0909,
                0xEFE7D8,
                [
                    0x36302D, 0xD0655B, 0x93AA74, 0xCCA055, 0x7B9BC0, 0xC185A8, 0x78ADA4, 0xCDC4B4,
                    0x8D877B, 0xEB8A7E, 0xB4CA92, 0xEAC57E, 0xA3BEDD, 0xDDA6C6, 0x9CCEC4, 0xF6F0E4,
                ],
            ),
            ColorScheme::Light => (
                0xE6DCC8,
                0x1B1716,
                [
                    0x1B1716, 0x962C23, 0x3F5925, 0x6E4C0E, 0x2A4E78, 0x7A3162, 0x1A5852, 0x4F483E,
                    0x645C50, 0xA43426, 0x4A6828, 0x7C570F, 0x32609A, 0x8C3E76, 0x1E6862, 0x2E2824,
                ],
            ),
        };
        TerminalColors {
            foreground: hex(foreground),
            background: hex(background),
            // El cursor lleva el color del texto en los dos modos.
            cursor: hex(foreground),
            palette: Palette::xterm(ansi.map(hex)),
        }
    }

    /// Lo que pide la nota 0007 (puntos 3 y 6): contestar a las consultas de
    /// color con los colores del tema, en los dos modos y cambiando de uno a
    /// otro en marcha. En P9 era un fallo conocido.
    #[test]
    fn contesta_a_osc_10_y_11_con_los_colores_del_tema() {
        let mut backend = backend();
        for (scheme, text, ground, red, scheme_reply) in [
            (
                ColorScheme::Dark,
                "efef/e7e7/d8d8",
                "0a0a/0909/0909",
                "d0d0/6565/5b5b",
                "\x1b[?997;1n",
            ),
            (
                ColorScheme::Light,
                "1b1b/1717/1616",
                "e6e6/dcdc/c8c8",
                "9696/2c2c/2323",
                "\x1b[?997;2n",
            ),
        ] {
            let colors = theme(scheme);
            backend.set_default_colors(&colors).unwrap();
            backend.set_color_scheme(scheme).unwrap();
            // Escritas a mano: el texto, el fondo, el cursor, el rojo y dos
            // de los que completa la fórmula de xterm.
            for (query, color) in [
                ("10", text),
                ("11", ground),
                ("12", text),
                ("4;1", red),
                ("4;196", "ffff/0000/0000"),
                ("4;255", "eeee/eeee/eeee"),
            ] {
                for end in ["\x07", "\x1b\\"] {
                    let reply = feed(&mut backend, format!("\x1b]{query};?{end}").as_bytes());
                    assert_eq!(
                        String::from_utf8(reply).unwrap(),
                        format!("\x1b]{query};rgb:{color}{end}"),
                        "{scheme:?}"
                    );
                }
            }
            // Los 256 de la paleta.
            for index in 0..=u8::MAX {
                let Rgb { r, g, b } = colors.palette[index];
                let reply = feed(&mut backend, format!("\x1b]4;{index};?\x07").as_bytes());
                assert_eq!(
                    String::from_utf8(reply).unwrap(),
                    format!("\x1b]4;{index};rgb:{r:02x}{r:02x}/{g:02x}{g:02x}/{b:02x}{b:02x}\x07"),
                    "{scheme:?}"
                );
            }
            assert_eq!(feed(&mut backend, b"\x1b[?996n"), scheme_reply.as_bytes());
        }
    }

    #[test]
    fn contesta_al_tema_que_se_le_dice() {
        let mut backend = backend();
        assert_eq!(feed(&mut backend, b"\x1b[?996n"), b"\x1b[?997;1n");
        backend.set_color_scheme(ColorScheme::Light).unwrap();
        assert_eq!(feed(&mut backend, b"\x1b[?996n"), b"\x1b[?997;2n");
    }

    #[test]
    fn los_trozos_cortan_por_bytes_y_por_filas_que_bajan() {
        let max = 256;
        assert_eq!(piece_len(b"", max), 0);
        assert_eq!(piece_len(b"abc", max), 3);
        assert_eq!(piece_len(&[b'a'; 5000], max), MAX_CHUNK);
        let lines = b"x\n".repeat(300);
        assert_eq!(piece_len(&lines, max), max * 2);
        let mixed = b"x\x0b\x0c".repeat(200);
        assert_eq!(piece_len(&mixed, max), 3 * max / 2);
        // Un tabulador y una secuencia pueden dejar el cursor en la última
        // columna, y el texto que sigue baja una fila: cuentan todas, sea
        // cual sea la secuencia, y también IND y NEL, de 7 y de 8 bits.
        assert_eq!(piece_len(&b"\tab".repeat(300), 10), 28);
        assert_eq!(piece_len(&b"\x1b8a".repeat(300), 10), 28);
        assert_eq!(piece_len(&b"\x1b[999Gab".repeat(300), 10), 73);
        assert_eq!(piece_len(&b"\x1bD".repeat(300), 10), 19);
        assert_eq!(piece_len(&b"\x1b\x84".repeat(300), 10), 19);
        assert_eq!(piece_len(&b"\x1b[\x85".repeat(300), 10), 28);
        // También el retroceso, que con el modo 1045 puede llevarlo allí.
        assert_eq!(piece_len(&b"\r\x08ab".repeat(300), 10), 38);
        // Lo demás no baja nada: el retorno, la campana, las letras y los
        // bytes de un carácter, aunque sean iguales que IND o NEL de 8 bits.
        assert_eq!(piece_len(&b"\r\x07DE".repeat(300), 10), 1200);
        assert_eq!(piece_len("Ä".repeat(300).as_bytes(), 10), 600);
        // El trozo baja como mucho las filas que se le dicen.
        assert_eq!(piece_len(&lines, 1), 2);
    }

    /// Las opciones con `lines` líneas de historial y `bytes` como límite.
    fn with_history(lines: usize, bytes: Option<usize>) -> TerminalOptions {
        TerminalOptions {
            scrollback_lines: lines,
            scrollback_max_bytes: bytes,
            ..OPTIONS
        }
    }

    #[test]
    fn las_filas_de_un_trozo_caben_en_lo_que_se_conserva_siempre() {
        let rows = |lines, bytes, cols| {
            max_rows_per_piece(history_limits(with_history(lines, bytes), cols).kept)
        };
        // Con historial, igual a cualquier anchura.
        for cols in [1, 80, 250, 2000, u16::MAX] {
            assert_eq!(rows(1, None, cols), MAX_ROWS_PER_PIECE);
            assert_eq!(rows(10_000, None, cols), MAX_ROWS_PER_PIECE);
        }
        // Sin él, según las filas de dos páginas; con un límite de bytes,
        // según las de una de las cortas.
        for (cols, hidden, limited) in [
            (1, MAX_ROWS_PER_PIECE, MAX_ROWS_PER_PIECE),
            (80, 948, 261),
            (250, 306, 84),
            (2000, 39, 9),
            (46_000, 3, 1),
        ] {
            assert_eq!(rows(0, None, cols), hidden, "{cols}");
            assert_eq!(rows(10_000, Some(0), cols), hidden, "{cols}");
            assert_eq!(rows(10_000, Some(1), cols), limited, "{cols}");
        }
        // Y sobran para las del texto que salta de fila en los demás bytes
        // del trozo: una por cada tantos como columnas.
        for cols in 1..=4096 {
            for (lines, bytes) in [(0, None), (1, None), (10_000, Some(1))] {
                let kept = history_limits(with_history(lines, bytes), cols).kept;
                let max = max_rows_per_piece(kept);
                let most = max + (MAX_CHUNK - max) / usize::from(cols);
                assert!(
                    kept > most || kept == 1,
                    "{cols} columnas, {lines} líneas: {most} filas y se conservan {kept}"
                );
            }
        }
    }

    #[test]
    fn la_cota_de_las_filas_de_una_pagina_baja_con_las_columnas() {
        assert_eq!(page_rows_bound(1), 25_600);
        assert_eq!(page_rows_bound(10), 4_655);
        assert_eq!(page_rows_bound(20), 2_439);
        assert_eq!(page_rows_bound(80), 633);
        assert_eq!(page_rows_bound(250), 204);
        assert_eq!(page_rows_bound(2000), 26);
        assert_eq!(page_rows_bound(46_000), 2);
        // Donde no cabe ni una fila, las páginas son más grandes.
        assert_eq!(page_rows_bound(46_001), 215);
        assert_eq!(page_rows_bound(u16::MAX), 215);
    }

    /// Las filas de cada página del historial que suelta la biblioteca con
    /// `cols` columnas, con un límite de una línea, que la hace soltar una
    /// página cada vez que empieza otra.
    fn measured_page_rows(cols: u16) -> Vec<usize> {
        let terminal = TerminalHandle::new(cols, 4).unwrap();
        let (lines, bytes) = (1usize, usize::MAX);
        // SAFETY: la terminal está viva y los valores son `size_t`, como
        // piden las opciones; la biblioteca los copia.
        unsafe {
            for (option, value) in [
                (ffi::OPT_SCROLLBACK_MAX_LINES, &lines),
                (ffi::OPT_SCROLLBACK_MAX_BYTES, &bytes),
            ] {
                set_option(&terminal, option, ptr::from_ref(value).cast(), "límite").unwrap();
            }
        }
        let history = || {
            // SAFETY: la terminal está viva y el dato es un `size_t`.
            unsafe {
                terminal_get::<usize>(terminal.raw(), ffi::DATA_SCROLLBACK_ROWS, "historial")
                    .unwrap()
                    .unwrap()
            }
        };
        let mut drops = Vec::new();
        let mut previous = history();
        // Tres páginas por la cota, y unas pocas filas más.
        for _ in 0..3 * page_rows_bound(cols) + 10 {
            // SAFETY: la terminal está viva y los bytes valen durante la
            // llamada.
            unsafe { ffi::ghostty_terminal_vt_write(terminal.raw(), b"x\r\n".as_ptr(), 3) };
            let now = history();
            if now < previous {
                // Subió una fila y se soltó una página entera.
                drops.push(previous + 1 - now);
            }
            previous = now;
        }
        drops
    }

    #[test]
    fn las_filas_de_una_pagina_no_pasan_de_la_cota_a_ninguna_anchura() {
        // Es lo que garantiza que se enseñan exactamente las líneas pedidas
        // (ver `history_limits`), y lo que cambia con el sistema: las cifras
        // de la cota se midieron en Windows x64 y se dedujeron para macOS
        // arm64, donde las páginas son de 16 KiB. La cota tampoco puede
        // pasar de mucho, porque es memoria de más.
        for cols in [
            1, 2, 3, 5, 8, 10, 15, 20, 40, 80, 120, 200, 250, 500, 1000, 2000, 4000,
        ] {
            let bound = page_rows_bound(cols);
            let drops = measured_page_rows(cols);
            assert!(drops.len() >= 2, "{cols} columnas: {drops:?}");
            for rows in &drops {
                // Con muchos estilos, una página se queda en el 68 %.
                assert!(
                    page_rows_floor(cols) * 100 <= rows * 68,
                    "{cols} columnas: una página de {rows} filas"
                );
                assert!(
                    *rows <= bound,
                    "{cols} columnas: una página de {rows} filas y la cota es {bound}"
                );
                assert!(
                    bound * 100 <= rows * 115 + 100,
                    "{cols} columnas: la cota, {bound}, pasa de una página de {rows} filas en más de un 15 %"
                );
            }
        }
        // Donde no cabe ni una fila en una página normal, las páginas son
        // más grandes, de 215 filas en los tres sistemas.
        for cols in [50_000, u16::MAX] {
            let drops = measured_page_rows(cols);
            assert!(drops.len() >= 2, "{cols} columnas: {drops:?}");
            for rows in &drops {
                assert_eq!(*rows, page_rows_bound(cols), "{cols} columnas");
            }
        }
    }

    #[test]
    fn el_limite_de_lineas_de_la_biblioteca_sigue_a_la_anchura() {
        // Si no subiera al estrechar, faltarían líneas; si no bajara al
        // ensanchar, la biblioteca guardaría miles de filas de más: a 250
        // columnas, 14.655 en vez de 10.204, unos 9 MB por terminal.
        let rows = 5;
        let size = |cols| GridSize::new(cols, rows).unwrap();
        let mut backend = GhosttyBackend::new(size(10), OPTIONS, InputConfig::ALL).unwrap();
        for cols in [10, 250, 10, 80, 20, 250] {
            backend
                .resize(size(cols), CellPixels::new(8, 16).unwrap())
                .unwrap();
            let read = |backend: &GhosttyBackend, data: i32| {
                // SAFETY: la terminal está viva y los dos datos que se piden
                // son `size_t`.
                unsafe { terminal_get::<usize>(backend.terminal.raw(), data, "el historial") }
                    .unwrap()
                    .unwrap()
            };
            let limit = history_limits(OPTIONS, cols).with_screen(rows).lines;
            assert_eq!(
                read(&backend, ffi::DATA_SCROLLBACK_MAX_LINES),
                limit,
                "{cols} columnas"
            );
            // Justo tras el cambio y mientras se llena, no guarda más.
            for _ in 0..20 {
                let stored = read(&backend, ffi::DATA_SCROLLBACK_ROWS);
                assert!(
                    stored <= limit,
                    "{cols} columnas: guarda {stored} filas y el límite es {limit}"
                );
                feed(&mut backend, "x\r\n".repeat(997).as_bytes());
            }
        }
    }

    #[test]
    fn la_biblioteca_guarda_siempre_varias_paginas_y_se_ensenan_las_lineas_pedidas() {
        let with = |lines: usize, bytes: Option<usize>, cols: u16| {
            let limits = history_limits(
                TerminalOptions {
                    scrollback_lines: lines,
                    scrollback_max_bytes: bytes,
                    ..OPTIONS
                },
                cols,
            );
            (limits.lines, limits.bytes, limits.shown)
        };
        // A la biblioteca, las pedidas más una página a esa anchura, por
        // arriba; se enseñan las pedidas. El límite de bytes pedido se
        // respeta, sin bajar del suelo.
        assert_eq!(with(10_000, None, 80), (10_633, usize::MAX, 10_000));
        assert_eq!(with(10_000, None, 20), (12_439, usize::MAX, 10_000));
        assert_eq!(
            with(20_000, Some(64 << 20), 250),
            (20_204, 64 << 20, 20_000)
        );
        assert_eq!(
            with(20_000, Some(1), 20),
            (22_439, HISTORY_FLOOR_BYTES, 20_000)
        );
        assert_eq!(with(9_999, None, 80), (10_632, usize::MAX, 9_999));
        assert_eq!(with(9_999, None, 1), (35_599, usize::MAX, 9_999));
        // Nunca menos de 10.000 líneas a la biblioteca.
        assert_eq!(with(500, None, 80), (10_000, usize::MAX, 500));
        assert_eq!(with(500, Some(64 << 20), 80), (10_000, 64 << 20, 500));
        assert_eq!(with(500, Some(1), 80), (10_000, HISTORY_FLOOR_BYTES, 500));
        assert_eq!(with(500, None, 10), (10_000, usize::MAX, 500));
        assert_eq!(with(6_000, None, 10), (10_655, usize::MAX, 6_000));
        // Sin historial no se enseña nada; la biblioteca guarda tres páginas.
        assert_eq!(with(0, None, 80), (3 * 633, usize::MAX, 0));
        assert_eq!(with(0, Some(1), 250), (3 * 204, usize::MAX, 0));
        assert_eq!(with(10_000, Some(0), 80), (3 * 633, usize::MAX, 0));
        // Sin desbordarse.
        assert_eq!(
            with(usize::MAX, None, 80),
            (usize::MAX, usize::MAX, u64::MAX)
        );

        // Sin historial, la primera línea es la de arriba de la pantalla.
        let size = GridSize::new(10, 3).unwrap();
        let options = TerminalOptions {
            scrollback_lines: 0,
            ..OPTIONS
        };
        let mut backend = GhosttyBackend::new(size, options, InputConfig::ALL).unwrap();
        feed(&mut backend, b"1\r\n2\r\n3\r\n4\r\n5");
        let bounds = backend.line_bounds();
        assert_eq!((bounds.first, bounds.last), (2, 4));
        assert_eq!(backend.scrollback_text(LineRange::new(0, 5)), "3\n4\n5");

        // Con dos líneas, esas dos.
        let options = TerminalOptions {
            scrollback_lines: 2,
            ..OPTIONS
        };
        let mut backend = GhosttyBackend::new(size, options, InputConfig::ALL).unwrap();
        feed(&mut backend, b"1\r\n2\r\n3\r\n4\r\n5\r\n6");
        let bounds = backend.line_bounds();
        assert_eq!((bounds.first, bounds.last), (1, 5));
        assert_eq!(
            backend.scrollback_text(LineRange::new(0, 6)),
            "2\n3\n4\n5\n6"
        );
    }
}
