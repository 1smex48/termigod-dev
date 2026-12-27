//! El contrato común de los backends, como funciones que lo comprueban.
//!
//! Las firmas de [`TerminalBackend`] no dicen todo lo que un backend tiene
//! que cumplir. Lo que falta está escrito en la documentación del trait y se
//! comprueba aquí, con funciones que reciben **una función que crea un
//! backend** de un tamaño dado y devuelven `Ok(())` o un
//! [`ContractViolation`] que dice qué regla falla, con qué bytes y qué se
//! esperaba.
//!
//! Hay siete reglas:
//!
//! - [`replies_from_first_byte`]: las respuestas salen en `replies` desde el
//!   primer byte.
//! - [`snapshot_reflects_everything_fed`]: `snapshot` refleja todo lo
//!   alimentado. [`snapshot_reflects_script`] comprueba lo mismo con los
//!   bytes que se le den, para pasarle un corpus.
//! - [`sync_hold_delivers_no_new_rows`]: la retención de la salida
//!   sincronizada (modo 2026) no entrega filas nuevas.
//! - [`tick_expires_sync_hold`]: `tick` vence la retención de la salida
//!   sincronizada a los 150 ms.
//! - [`color_queries_use_default_colors`]: las consultas de color contestan
//!   con los colores que se le dieron.
//! - [`scroll_moves_only_what_is_seen`]: moverse por el historial solo cambia
//!   lo que se ve.
//! - [`text_between_cells_is_what_is_written`]: el texto entre dos celdas es lo
//!   que hay escrito entre ellas.
//!
//! # Cómo se usa
//!
//! Es código de pruebas, y por eso va tras la feature `contract`: la app no
//! lo compila. El crate de cada backend lo pide solo para sus tests,
//!
//! ```toml
//! [dev-dependencies]
//! tg-vt = { workspace = true, features = ["contract"] }
//! ```
//!
//! y llama a cada función desde un test, con una función que crea su
//! backend:
//!
//! ```no_run
//! # use std::time::Instant;
//! # use tg_vt::{
//! #     CellPixels, ColorScheme, Frame, GridSize, InputEvent, LineBounds, LineRange, Result,
//! #     SnapshotKind, TermEvent, TerminalBackend,
//! # };
//! # struct MyBackend(GridSize);
//! # impl MyBackend {
//! #     fn new(size: GridSize) -> Result<Self> {
//! #         Ok(Self(size))
//! #     }
//! # }
//! # impl TerminalBackend for MyBackend {
//! #     fn feed(&mut self, _: &[u8], _: &mut Vec<u8>) -> Result<()> {
//! #         Ok(())
//! #     }
//! #     fn resize(&mut self, size: GridSize, _: CellPixels) -> Result<()> {
//! #         self.0 = size;
//! #         Ok(())
//! #     }
//! #     fn snapshot(&mut self, _: SnapshotKind) -> Result<Frame> {
//! #         Ok(Frame::blank(self.0))
//! #     }
//! #     fn encode_input(&mut self, _: &InputEvent, _: &mut Vec<u8>) -> Result<()> {
//! #         Ok(())
//! #     }
//! #     fn drain_events(&mut self) -> Vec<TermEvent> {
//! #         Vec::new()
//! #     }
//! #     fn next_deadline(&self) -> Option<Instant> {
//! #         None
//! #     }
//! #     fn tick(&mut self, _: Instant) {}
//! #     fn set_color_scheme(&mut self, _: ColorScheme) -> Result<()> {
//! #         Ok(())
//! #     }
//! #     fn line_bounds(&self) -> LineBounds {
//! #         Frame::blank(self.0).lines
//! #     }
//! #     fn scrollback_text(&self, _: LineRange) -> String {
//! #         String::new()
//! #     }
//! # }
//! use tg_vt::contract;
//!
//! contract::replies_from_first_byte(|size| Ok(Box::new(MyBackend::new(size)?)))?;
//! contract::snapshot_reflects_everything_fed(|size| Ok(Box::new(MyBackend::new(size)?)))?;
//! contract::sync_hold_delivers_no_new_rows(|size| Ok(Box::new(MyBackend::new(size)?)))?;
//! contract::tick_expires_sync_hold(|size| Ok(Box::new(MyBackend::new(size)?)))?;
//! contract::color_queries_use_default_colors(|size| Ok(Box::new(MyBackend::new(size)?)))?;
//! contract::scroll_moves_only_what_is_seen(|size| Ok(Box::new(MyBackend::new(size)?)))?;
//! contract::text_between_cells_is_what_is_written(|size| Ok(Box::new(MyBackend::new(size)?)))?;
//! # Ok::<(), contract::ContractViolation>(())
//! ```
//!
//! En un test, un `unwrap()` sobre el resultado enseña el mensaje entero.
//!
//! Las funciones crean varios backends, de tamaños distintos, y les dan
//! siempre los mismos bytes: no usan la red ni el disco. Del reloj, las dos
//! de la salida sincronizada y la de moverse por el historial leen la hora una
//! vez, con `Instant::now()`, como origen, y dan a `tick` esa hora más unos
//! milisegundos fijos, sin esperar: el resultado no depende de lo que tarden.

mod colors;
mod scroll;
mod text;

use std::fmt;
use std::time::{Duration, Instant};

use tg_types::GridSize;

use crate::{
    CellPixels, Frame, FrameRow, InputEvent, Key, KeyAction, KeyEvent, LineRange, Modifiers,
    SnapshotKind, TerminalBackend,
};

/// La primera regla, tal como la nombran los mensajes.
pub const REPLIES_RULE: &str = "las respuestas salen en `replies` desde el primer byte";

/// La segunda regla, tal como la nombran los mensajes.
pub const SNAPSHOT_RULE: &str = "`snapshot` refleja todo lo alimentado";

/// La tercera regla, tal como la nombran los mensajes.
pub const SYNC_RULE: &str =
    "la retención de la salida sincronizada (modo 2026) no entrega filas nuevas";

/// La cuarta regla, tal como la nombran los mensajes.
pub const TICK_RULE: &str = "`tick` vence la retención de la salida sincronizada a los 150 ms";

/// La quinta regla, tal como la nombran los mensajes.
pub const COLORS_RULE: &str = "las consultas de color contestan con los colores que se le dieron";

/// La sexta regla, tal como la nombran los mensajes.
pub const SCROLL_RULE: &str = "moverse por el historial solo cambia lo que se ve";

/// La séptima regla, tal como la nombran los mensajes.
pub const TEXT_RULE: &str = "el texto entre dos celdas es lo que hay escrito entre ellas";

/// Un backend no cumple una regla del contrato común.
///
/// El mensaje dice qué regla es y, en [`detail`](Self::detail), qué se hizo,
/// qué se esperaba y qué hubo. `Debug` enseña lo mismo que `Display`, para
/// que el `unwrap()` de un test lo deje legible.
#[derive(Clone, PartialEq, Eq)]
pub struct ContractViolation {
    rule: &'static str,
    detail: String,
}

impl ContractViolation {
    /// La regla incumplida: [`REPLIES_RULE`], [`SNAPSHOT_RULE`],
    /// [`SYNC_RULE`], [`TICK_RULE`], [`COLORS_RULE`] o [`SCROLL_RULE`].
    pub fn rule(&self) -> &'static str {
        self.rule
    }

    /// Qué se hizo, qué se esperaba y qué hubo.
    pub fn detail(&self) -> &str {
        &self.detail
    }
}

impl fmt::Display for ContractViolation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "contrato de `TerminalBackend` incumplido, «{}»: {}",
            self.rule, self.detail
        )
    }
}

impl fmt::Debug for ContractViolation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

impl std::error::Error for ContractViolation {}

/// Comprueba la regla «las respuestas salen en `replies` desde el primer
/// byte».
///
/// `new_backend` crea un backend recién arrancado del tamaño que se le pide;
/// se le llama varias veces. Con backends nuevos cada vez, comprueba que:
///
/// 1. El primer `feed` de un backend, con solo una consulta de posición del
///    cursor (`CSI 6 n`), deja la respuesta en `replies`, sin haber pedido
///    ningún fotograma.
/// 2. Lo mismo con la consulta de atributos del dispositivo (`CSI c`): la
///    respuesta tiene la forma `CSI ? … c`.
/// 3. Con la consulta partida en un `feed` por byte, la respuesta llega con
///    el último.
/// 4. Dos consultas en un mismo `feed`, con texto entre ellas, se contestan
///    en orden y cada una con la posición del cursor en su momento.
/// 5. La respuesta se añade al final de `replies`, sin tocar lo que hubiera.
/// 6. No llega nada más tarde: ni en el `feed` que sigue a un `snapshot`, ni
///    en el que sigue a `drain_events`.
/// 7. Un `feed` con solo texto no deja nada en `replies`.
/// 8. Pedir un fotograma no cambia nada de lo anterior: tras un `snapshot`,
///    la consulta de posición del cursor se contesta en su `feed` y con la
///    posición del cursor en ese momento, no la del fotograma, y la de
///    atributos del dispositivo, también en su `feed`.
/// 9. Cambiar el tamaño, tampoco: tras un `resize`, el `feed` siguiente deja
///    en `replies` la respuesta a su consulta y nada más, sin el modo 2048 y
///    con él, y también tras un `resize` que no cambia el tamaño; y una
///    consulta partida en dos `feed` con un `resize` entre los dos se
///    contesta con su último byte. El aviso de tamaño del modo 2048 lo
///    escribe quien llama a `resize`, con
///    [`in_band_size_report`](crate::in_band_size_report).
/// 10. En la pantalla alternativa se contesta igual: la posición del cursor
///     es la que tiene en esa pantalla, y la consulta de atributos del
///     dispositivo se contesta en su `feed`.
pub fn replies_from_first_byte<F>(mut new_backend: F) -> Result<(), ContractViolation>
where
    F: FnMut(GridSize) -> crate::Result<Box<dyn TerminalBackend>>,
{
    let mut check = Checker {
        rule: REPLIES_RULE,
        new_backend: &mut new_backend,
    };
    check.reply_in_first_feed()?;
    check.device_attributes()?;
    check.reply_waits_for_last_byte()?;
    check.replies_in_order()?;
    check.replies_are_appended()?;
    check.nothing_arrives_later()?;
    check.text_has_no_reply()?;
    check.replies_ignore_frames()?;
    check.replies_ignore_resizes()?;
    check.replies_in_the_alternate_screen()
}

/// Comprueba la regla «`snapshot` refleja todo lo alimentado».
///
/// `new_backend` crea un backend recién arrancado del tamaño que se le pide;
/// se le llama muchas veces. Comprueba que:
///
/// 1. El primer `snapshot(SinceLast)` de un backend es completo, del tamaño
///    pedido, está vacío, tiene el cursor arriba a la izquierda, no dice que
///    haya una retención de salida sincronizada y numera sus filas desde la
///    línea 0, igual que `line_bounds()`.
/// 2. Tras un `feed` con texto, `snapshot(Full)` lo trae, con el cursor
///    detrás; y tras otro `feed`, el fotograma siguiente trae lo de los dos.
/// 3. Con más líneas que filas, la pantalla se desplaza, y
///    [`Frame::top_line`] y [`Frame::lines`] cuentan las líneas que salieron
///    por arriba y coinciden con `line_bounds()`. La cuenta no depende de
///    cuántas líneas conserve el historial: es la misma aunque suelte las
///    más antiguas. Con las ocho líneas que se escriben, el historial solo
///    rota si conserva menos de tres, así que cada backend llama también a
///    esta función con otra que lo crea con un historial así de corto, si su
///    núcleo lo admite.
/// 4. Con varios `feed` entre dos fotogramas, el `snapshot(SinceLast)` trae
///    lo que cambió en todos, no solo en el último.
/// 5. El `snapshot(SinceLast)` que sigue a un `snapshot(Full)` trae lo que
///    cambió desde ese fotograma completo.
/// 6. El `snapshot(SinceLast)` que sigue a un `resize` que agranda es
///    completo, del tamaño nuevo, conserva lo escrito y coincide con
///    `line_bounds()`; y lo que se escribe después, también en las filas que
///    el `resize` añadió, sale en el fotograma parcial siguiente.
/// 7. El `snapshot(SinceLast)` que sigue a un `resize` que encoge es
///    completo, es el mismo que da un backend al que no se le pidió ningún
///    fotograma antes del `resize` y coincide con `line_bounds()`. Qué queda
///    en la pantalla al encoger lo decide cada núcleo, y no se comprueba.
/// 8. Con `feed` entre un `resize` y el fotograma siguiente, que es lo normal
///    en la app, porque el programa redibuja al cambiar de tamaño: el
///    fotograma que sigue a un `resize` que agranda o que encoge es
///    completo, y lo que suman los fotogramas es lo mismo que da un backend
///    nuevo que recibe los mismos `feed` y los mismos `resize` sin que se le
///    pida ningún fotograma por el camino. Lo mismo tras dos `resize` que
///    vuelven al tamaño del fotograma anterior y tras uno que no cambia el
///    tamaño, aunque entonces el fotograma puede ser parcial.
/// 9. Con cada uno de los guiones que trae esta función (texto en trozos,
///    borrados, desplazamiento, ajuste automático, secuencias de escape y
///    caracteres UTF-8 cortados entre dos `feed`, caracteres anchos que no
///    caben al final de la fila, título, modos y pantalla alternativa,
///    estilos, un mismo texto al que solo se le cambia el estilo, una
///    consulta en mitad del texto y caracteres que se combinan con la celda
///    anterior), se cumple lo que comprueba [`snapshot_reflects_script`].
///
/// Además, cada fotograma tiene que pasar [`Frame::validate`], y el que se
/// pide con `Full` tiene que ser completo.
///
/// Entre los guiones están los cinco textos con los que la nota de decisión
/// 0004 midió el «fotograma atrasado» de libghostty: un carácter que se pega
/// a la celda anterior y llega en un `feed` posterior, cuando esa fila ya se
/// había leído. Cada texto va en cinco guiones: con el modo 2027 como
/// arranca, apagado y encendido; con el modo encendido y, en el `feed` del
/// carácter, apagado justo antes y encendido justo después; y con el modo
/// apagado y el carácter seguido de un salto de línea en el mismo `feed`.
pub fn snapshot_reflects_everything_fed<F>(mut new_backend: F) -> Result<(), ContractViolation>
where
    F: FnMut(GridSize) -> crate::Result<Box<dyn TerminalBackend>>,
{
    let mut check = Checker {
        rule: SNAPSHOT_RULE,
        new_backend: &mut new_backend,
    };
    check.fresh_backend()?;
    check.plain_text()?;
    check.scroll_numbering()?;
    check.several_feeds_per_frame()?;
    check.partial_after_full()?;
    check.after_resize()?;
    check.after_shrinking_resize()?;
    for sequence in &SEQUENCES {
        check.sequence(sequence)?;
    }
    for script in built_in_scripts() {
        let size = check.grid(script.cols, script.rows)?;
        let chunks: Vec<&[u8]> = script.chunks.iter().map(Vec::as_slice).collect();
        check.script(&script.name, size, &chunks)?;
    }
    Ok(())
}

/// Comprueba la regla «`snapshot` refleja todo lo alimentado» con los bytes
/// que se le dan: `chunks`, un trozo por `feed`.
///
/// Tras cada trozo crea un backend **nuevo** de tamaño `size`, que recibe
/// todos los bytes hasta ese trozo en un solo `feed` y al que se le pide un
/// único `snapshot(Full)`. Es la referencia. Con ella compara otros cuatro
/// backends del mismo tamaño, que reciben los bytes trozo a trozo y a los que
/// se les piden los fotogramas de cuatro maneras:
///
/// - Un `snapshot(Full)` tras cada trozo. Tiene que dar lo mismo que la
///   referencia.
/// - Un `snapshot(SinceLast)` tras cada trozo. Sus fotogramas, aplicados uno
///   sobre otro con [`Frame::apply`], tienen que dar lo mismo que la
///   referencia. Entre cada `feed` y su fotograma se le hace lo que la app
///   hace en su bucle, que no tiene que cambiar lo que trae el fotograma:
///   recoger los eventos con `drain_events`, leer las líneas con
///   `line_bounds` y `scrollback_text`, y codificar una tecla con
///   `encode_input`.
/// - Un `snapshot(SinceLast)` antes del primer trozo y, después, uno cada
///   dos o tres trozos y otro tras el último: es lo normal en la app, donde
///   llegan varios `feed` entre dos fotogramas. Aplicados uno sobre otro,
///   tienen que dar lo mismo que la referencia cada vez que se piden.
/// - Un `snapshot(Full)` tras un trozo y un `snapshot(SinceLast)` tras el
///   siguiente, alternando. Aplicados uno sobre otro, tienen que dar lo
///   mismo que la referencia.
///
/// «Lo mismo» es lo que ve quien pinta: el texto y el estilo de cada celda,
/// su grafema y su enlace, el cursor, los modos, el título y las líneas. El
/// orden de las tablas de una fila no cuenta.
///
/// Ninguno de esos backends recibe la hora con `tick`, y un backend que
/// cumple la regla de [`tick_expires_sync_hold`] no retiene sin hora. Así
/// que los bytes pueden abrir retenciones de salida sincronizada (modo
/// 2026), como las abren las sesiones reales, y se comparan como si no las
/// hubiera: lo que hace la retención se comprueba aparte, en
/// [`sync_hold_delivers_no_new_rows`].
pub fn snapshot_reflects_script<F>(
    mut new_backend: F,
    size: GridSize,
    chunks: &[&[u8]],
) -> Result<(), ContractViolation>
where
    F: FnMut(GridSize) -> crate::Result<Box<dyn TerminalBackend>>,
{
    let mut check = Checker {
        rule: SNAPSHOT_RULE,
        new_backend: &mut new_backend,
    };
    check.script("", size, chunks)
}

/// Comprueba la regla «la retención de la salida sincronizada (modo 2026) no
/// entrega filas nuevas».
///
/// `new_backend` crea un backend recién arrancado del tamaño que se le pide;
/// se le llama varias veces. Como hace quien lleva un backend, antes de cada
/// `feed` le da la hora con `tick`, unos milisegundos después de la
/// anterior: nunca tanto como para que venza el plazo, que se comprueba en
/// [`tick_expires_sync_hold`]. Comprueba que:
///
/// 1. Tras un fotograma, un `feed` que abre una retención con
///    `ESC [ ? 2026 h` y después oculta el cursor, cambia el título, escribe
///    y desplaza la pantalla no cambia lo que se ve: lo que suma
///    `snapshot(SinceLast)` es el último fotograma de antes de la retención
///    (filas, cursor con su posición y si se ve, título y líneas), con
///    [`Frame::sync_held`] puesto y los modos al día, el 2026 incluido; y
///    `snapshot(Full)` trae las mismas filas.
/// 2. Durante la retención, las respuestas siguen saliendo en su `feed`, con
///    el cursor de ese momento: en un backend sin ningún fotograma, y en uno
///    que ya entregó alguno, donde el cursor del fotograma no es el de ahora.
/// 3. Al cerrarse la retención con `ESC [ ? 2026 l`, el fotograma siguiente
///    ya no lleva `sync_held`, y lo que suman los fotogramas es todo lo
///    alimentado, también lo que llegó durante la retención: lo mismo que un
///    backend nuevo que recibe el mismo texto sin la retención. También si
///    durante la retención se pidió un `snapshot(Full)`, que no da por
///    entregado lo retenido.
/// 4. Un `feed` que abre una retención, escribe, desplaza la pantalla y la
///    cierra, que es como los programas usan el modo 2026, no retiene nada:
///    el fotograma siguiente no lleva `sync_held` y trae todo lo alimentado.
/// 5. Un `feed` que abre una retención, la cierra y abre otra deja la
///    segunda abierta, y retiene igual; y tras cerrarla, otra retención
///    repite el último fotograma entregado.
/// 6. Con una retención abierta antes del primer fotograma, ese fotograma
///    sale completo y al día, porque no hay uno anterior que repetir, y con
///    `sync_held`; y los siguientes repiten ese.
/// 7. Un `resize` al mismo tamaño no toca la retención. Uno que cambia el
///    tamaño la cierra, como hace libghostty: el fotograma que lo sigue sale
///    completo, al día y sin `sync_held`. Si el modo 2026 sigue puesto lo
///    decide cada núcleo, y no se comprueba; un `ESC [ ? 2026 h` posterior
///    abre otra retención, esté puesto o no.
///
/// Además, cada fotograma tiene que pasar [`Frame::validate`], y el que se
/// pide con `Full` tiene que ser completo.
pub fn sync_hold_delivers_no_new_rows<F>(mut new_backend: F) -> Result<(), ContractViolation>
where
    F: FnMut(GridSize) -> crate::Result<Box<dyn TerminalBackend>>,
{
    let mut check = Checker {
        rule: SYNC_RULE,
        new_backend: &mut new_backend,
    };
    let t0 = Instant::now();
    check.hold_freezes_frames(t0)?;
    check.replies_during_hold(t0)?;
    check.close_delivers_everything(t0, false)?;
    check.close_delivers_everything(t0, true)?;
    check.open_and_close_in_one_feed(t0)?;
    check.reopened_in_the_same_feed(t0)?;
    check.hold_before_first_frame(t0)?;
    check.resize_ends_hold(t0)
}

/// Comprueba la regla «`tick` vence la retención de la salida sincronizada a
/// los 150 ms».
///
/// `new_backend` crea un backend recién arrancado del tamaño que se le pide;
/// se le llama varias veces. La hora no sale del reloj: la función toma
/// `Instant::now()` una vez, como origen (t0), y da a `tick` esa hora más
/// unos milisegundos, sin esperar. Comprueba que:
///
/// 1. Sin retención, [`next_deadline`](TerminalBackend::next_deadline) da
///    `None` aunque el backend haya recibido la hora.
/// 2. Una retención cuenta desde la última hora que recibió `tick` antes de
///    abrirse, y dura 150 ms ([`SYNC_HOLD_TIMEOUT`](crate::SYNC_HOLD_TIMEOUT)):
///    con `tick(t0)`, un `feed`, `tick(t0 + 40ms)` y un `feed` que la abre,
///    `next_deadline()` da t0 + 190ms.
/// 3. Un `tick` antes del plazo no lo mueve ni vence la retención, y el
///    fotograma sigue con `sync_held`.
/// 4. Un `tick` con el plazo la vence: `next_deadline()` da `None`; el
///    fotograma siguiente no lleva `sync_held` y trae todo lo alimentado,
///    también lo que llegó durante la retención; el modo 2026 sigue puesto,
///    porque vencer no cambia nada para el programa; y lo que llega después
///    sin otro `ESC [ ? 2026 h` sale sin retener.
/// 5. Tras vencer, el siguiente `ESC [ ? 2026 h` abre otra retención, que
///    cuenta desde la última hora y que el fotograma respeta otra vez.
/// 6. Una hora anterior a la última que recibió no cuenta: tras
///    `tick(t0 + 500ms)` y `tick(t0 + 300ms)`, la retención que se abre vence
///    en t0 + 650ms; y con ella abierta, otra hora anterior no la vence ni
///    la mueve, y el fotograma sigue con `sync_held`.
/// 7. Otro `ESC [ ? 2026 h` con la retención abierta no la alarga.
/// 8. Un backend que no ha recibido nunca un `tick` no retiene: con un
///    `feed` que abre una retención, `next_deadline()` da `None` y el
///    fotograma sale al día y sin `sync_held`.
/// 9. Al cerrarse la retención con `ESC [ ? 2026 l`, `next_deadline()` vuelve
///    a dar `None`, también si se abrió en el mismo `feed`; un `resize` al
///    mismo tamaño no cambia el plazo, y uno que cambia el tamaño lo quita.
///
/// Además, cada fotograma tiene que pasar [`Frame::validate`].
pub fn tick_expires_sync_hold<F>(mut new_backend: F) -> Result<(), ContractViolation>
where
    F: FnMut(GridSize) -> crate::Result<Box<dyn TerminalBackend>>,
{
    let mut check = Checker {
        rule: TICK_RULE,
        new_backend: &mut new_backend,
    };
    let t0 = Instant::now();
    check.no_deadline_without_hold(t0)?;
    check.hold_lifetime(t0)?;
    check.earlier_tick_ignored(t0)?;
    check.reopen_does_not_extend(t0)?;
    check.no_tick_no_hold()?;
    check.close_clears_deadline(t0)
}

/// Comprueba la regla «las consultas de color contestan con los colores que
/// se le dieron», que explica
/// [`set_default_colors`](TerminalBackend::set_default_colors).
///
/// `new_backend` crea un backend recién arrancado del tamaño que se le pide;
/// se le llama varias veces. Usa dos juegos de colores, sin ningún color
/// repetido en un juego ni entre los dos, y comprueba que:
///
/// 1. `set_default_colors` acepta los colores. Un backend que se queda con la
///    implementación por defecto falla aquí, con su error.
/// 2. Con unos colores puestos antes del primer `feed`, `OSC 10`, `11` y `12`
///    con `?` contestan con ellos, en el formato exacto (`rgb:rrrr/gggg/bbbb`,
///    con cada byte repetido y en minúsculas) y con el final de la consulta,
///    BEL o `ESC \`; y los 256 índices de `OSC 4`, cada uno en su secuencia y
///    todos en un solo `feed`, con el suyo y en orden, también con los dos
///    finales.
/// 3. Con otros colores puestos en marcha, el `snapshot(Full)` de antes de la
///    llamada y el de después son iguales, el `feed` siguiente no trae
///    ninguna respuesta que no se pidiera, tampoco el aviso de cambio de tema
///    si el programa lo pidió con el modo 2031, y las consultas contestan con
///    los nuevos. Y la llamada no da por entregado lo que cambió en la
///    pantalla antes de ella: el `snapshot(SinceLast)` siguiente lo trae.
/// 4. Una consulta partida en dos `feed`, por cualquiera de sus sitios,
///    contesta en el segundo. Se mira con la del fondo y con la de un índice
///    de la paleta, con los dos finales. Y si entre los dos `feed` se cambian
///    los colores, la consulta no se pierde: contesta con los nuevos.
/// 5. Lo que hace el programa con los colores:
///    - Lo que cambia con `OSC 10`, `11`, `12` y `OSC 4 ; n`, con un índice
///      de los 16 de ANSI o de los otros 240, escrito como `#rrggbb` (y
///      acabado en BEL) o como `rgb:rr/gg/bb` (y acabado en `ESC \`), no
///      contesta nada, se contesta después y sobrevive a otra llamada a
///      `set_default_colors`, también si el valor es el mismo que ya había.
///    - `OSC 104 ; 1` y `OSC 104 ; 1 ; 200` devuelven esos índices a los
///      colores de la última llamada; `OSC 104`, la paleta entera; y
///      `OSC 110`, `111` y `112`, cada uno el suyo. Cada uno, en un backend
///      nuevo y con los dos finales, no contesta nada y no toca los demás
///      colores que cambió el programa.
///    - Un cambio y un reinicio partidos en dos `feed`, por cualquiera de sus
///      sitios, valen igual.
///    - Una consulta, un cambio y otra consulta del mismo color en un solo
///      `feed` dan dos respuestas, cada una con el color del momento de su
///      consulta. Y las consultas de color mezcladas con otras (`CSI 6 n` y
///      `CSI c`) se contestan en el orden en que llegaron: hay programas que
///      mandan `CSI c` detrás para saber si el terminal contesta a la de
///      color.
/// 6. `ESC c`, en un `feed` o partido en dos, devuelve la paleta, el texto, el
///    fondo y el cursor a los colores de la última llamada, y no contesta
///    nada; un cambio del programa que llega detrás de `ESC c` en el mismo
///    `feed` se conserva; y una consulta que llega detrás contesta ya con los
///    colores de la última llamada.
/// 7. Un `resize`, que agranda o que encoge, no toca ni los colores que se le
///    dieron ni los que cambió el programa.
///
/// No comprueba lo que no fija el trait: `CSI ! p`, `OSC 21`, los nombres de
/// color de X11 ni lo que contesta un backend antes de la primera llamada.
/// Tampoco algunos casos en los que valen las mismas reglas: una consulta y
/// un cambio del mismo índice dentro de una sola secuencia
/// (`OSC 4 ; 1 ; ? ; 1 ; #ffffff`), los colores con la pantalla alternativa
/// activa o con una retención del modo 2026 abierta, ni otra llamada a
/// `set_default_colors` después de `ESC c`.
///
/// Además, cada fotograma tiene que pasar [`Frame::validate`].
pub fn color_queries_use_default_colors<F>(mut new_backend: F) -> Result<(), ContractViolation>
where
    F: FnMut(GridSize) -> crate::Result<Box<dyn TerminalBackend>>,
{
    let mut check = Checker {
        rule: COLORS_RULE,
        new_backend: &mut new_backend,
    };
    check.colors_before_the_first_feed()?;
    check.colors_change_while_running()?;
    check.split_color_query()?;
    check.colors_change_inside_a_query()?;
    check.colors_changed_by_the_program()?;
    check.color_resets()?;
    check.split_color_changes()?;
    check.color_at_the_time_of_the_query()?;
    check.color_replies_in_order()?;
    check.full_reset_restores_colors()?;
    check.colors_after_resize()
}

/// Comprueba la regla «moverse por el historial solo cambia lo que se ve», que
/// explica [`scroll`](TerminalBackend::scroll).
///
/// `new_backend` crea un backend recién arrancado del tamaño que se le pide;
/// se le llama muchas veces. Lo que se tiene que ver sale de un backend de 30
/// filas, que nunca se desplaza y enseña a la vez todas las líneas: con la
/// línea `L` arriba, las cinco filas de otro son las cinco seguidas de aquel
/// desde la `L`, con sus estilos, y el cursor, el suyo. Hasta dónde se puede
/// subir lo dice `line_bounds()`. Comprueba que:
///
/// 1. Tras cada uno de unos movimientos por el historial, también los que se
///    pasan de sus extremos, lo que suman los fotogramas de
///    `snapshot(SinceLast)` y lo que trae `snapshot(Full)` son las líneas que
///    tocan ([`Scroll::target`](crate::Scroll::target)); y lo mismo si se
///    pide un fotograma cada varios movimientos. `line_bounds()` no cambia.
/// 2. `scrollback_text` da lo mismo que antes de moverse, `drain_events` no
///    trae nada, y la consulta de posición del cursor se contesta con la que
///    tiene en la pantalla.
/// 3. Con el historial a la vista, lo que llega no mueve lo que se ve, salvo
///    que el historial suelte la línea de arriba; lo que cambia en las filas
///    de la pantalla que se ven sale en el fotograma siguiente; y tras
///    [`Scroll::Bottom`](crate::Scroll::Bottom) lo que llega vuelve a moverlo.
/// 4. Borrar el historial con `CSI 3 J` devuelve a la pantalla en ese momento,
///    aunque en el mismo `feed` lleguen después líneas nuevas.
/// 5. Un `resize`, que agranda o que encoge, en filas, en columnas o en las
///    dos cosas, conserva la línea de arriba, también con lo que llega
///    después. Si al crecer en filas ya está en la pantalla, se ve la
///    pantalla.
/// 6. En la pantalla alternativa se ve lo mismo que en un backend que no se ha
///    movido nunca, y los movimientos no hacen nada; al salir se vuelve a
///    donde se estaba, o a la pantalla si se pidió
///    [`Scroll::Bottom`](crate::Scroll::Bottom).
/// 7. Un movimiento durante una retención de la salida sincronizada no cambia
///    lo que se ve hasta que se cierra o vence, y entonces sí.
///
/// Con un historial largo no se ve qué pasa cuando suelta la línea de arriba,
/// así que cada backend llama también a esta función con otra que lo crea con
/// un historial corto, si su núcleo lo admite. Sin historial ningún
/// movimiento hace nada, y se comprueba eso.
///
/// No comprueba qué hace el reinicio completo (`ESC c`), que no borra el
/// historial en todos los núcleos, ni las líneas largas que un cambio de
/// columnas parte de otra manera.
///
/// Además, cada fotograma tiene que pasar [`Frame::validate`].
pub fn scroll_moves_only_what_is_seen<F>(mut new_backend: F) -> Result<(), ContractViolation>
where
    F: FnMut(GridSize) -> crate::Result<Box<dyn TerminalBackend>>,
{
    let mut check = Checker {
        rule: SCROLL_RULE,
        new_backend: &mut new_backend,
    };
    check.scroll_through_the_history()?;
    check.scroll_is_not_seen_from_the_program()?;
    check.output_does_not_move_what_is_read()?;
    check.cleared_history_returns_to_the_screen()?;
    check.resize_keeps_the_top_line()?;
    check.alternate_screen_does_not_scroll()?;
    check.scroll_waits_for_the_hold(Instant::now())
}

/// Comprueba la regla «el texto entre dos celdas es lo que hay escrito entre
/// ellas», que explica [`text`](TerminalBackend::text).
///
/// `new_backend` crea un backend recién arrancado del tamaño que se le pide.
/// Lo que se espera sale de las celdas de un backend de 30 filas, que enseña a
/// la vez todas las líneas. Comprueba que:
///
/// 1. Entre dos celdas cualesquiera, en cualquier orden, sale lo que hay de una
///    a otra, con líneas partidas, vacías, con caracteres anchos (también el
///    que no cupo al final de una fila) y con acentos aparte; y de lo que ya no
///    se conserva o no existe, nada.
/// 2. Da igual qué parte del historial se vea.
/// 3. Pedirlo entre un `feed` y su fotograma no quita nada de este.
/// 4. En la pantalla alternativa sale lo que hay en ella.
///
/// No mira los espacios del final de cada línea ni las líneas vacías del final,
/// que fija el corpus. Como la de moverse por el historial, se llama también con
/// un historial corto.
pub fn text_between_cells_is_what_is_written<F>(mut new_backend: F) -> Result<(), ContractViolation>
where
    F: FnMut(GridSize) -> crate::Result<Box<dyn TerminalBackend>>,
{
    let mut check = Checker {
        rule: TEXT_RULE,
        new_backend: &mut new_backend,
    };
    check.text_between_any_two_cells()?;
    check.text_outside_the_terminal()?;
    check.text_with_the_history_in_view()?;
    check.text_reading_changes_nothing()?;
    check.text_in_the_alternate_screen()
}

/// La consulta de posición del cursor.
const CURSOR_QUERY: &[u8] = b"\x1b[6n";

/// La función que crea un backend, tras un puntero.
type NewBackend<'a> = &'a mut dyn FnMut(GridSize) -> crate::Result<Box<dyn TerminalBackend>>;

/// Lo que comparten las comprobaciones de una regla.
struct Checker<'a> {
    rule: &'static str,
    new_backend: NewBackend<'a>,
}

impl Checker<'_> {
    fn violation(&self, detail: String) -> ContractViolation {
        ContractViolation {
            rule: self.rule,
            detail,
        }
    }

    fn fail<T>(&self, detail: String) -> Result<T, ContractViolation> {
        Err(self.violation(detail))
    }

    fn grid(&self, cols: u16, rows: u16) -> Result<GridSize, ContractViolation> {
        GridSize::new(cols, rows).map_err(|error| self.violation(error.to_string()))
    }

    fn backend(&mut self, size: GridSize) -> Result<Box<dyn TerminalBackend>, ContractViolation> {
        (self.new_backend)(size).map_err(|error| {
            self.violation(format!(
                "no se pudo crear un backend de {size} para comprobarla: {error}"
            ))
        })
    }

    fn backend_of(
        &mut self,
        cols: u16,
        rows: u16,
    ) -> Result<Box<dyn TerminalBackend>, ContractViolation> {
        let size = self.grid(cols, rows)?;
        self.backend(size)
    }

    fn feed(
        &self,
        backend: &mut dyn TerminalBackend,
        bytes: &[u8],
        replies: &mut Vec<u8>,
    ) -> Result<(), ContractViolation> {
        backend.feed(bytes, replies).map_err(|error| {
            self.violation(format!(
                "`feed` falló con los bytes {}: {error}",
                show(bytes)
            ))
        })
    }

    /// Pide un fotograma y comprueba que está bien formado y que, si se
    /// pidió completo, lo es.
    fn snapshot(
        &self,
        backend: &mut dyn TerminalBackend,
        kind: SnapshotKind,
        when: &str,
    ) -> Result<Frame, ContractViolation> {
        let frame = backend.snapshot(kind).map_err(|error| {
            self.violation(format!("{when}, `snapshot({kind:?})` falló: {error}"))
        })?;
        if let Err(error) = frame.validate() {
            return self.fail(format!(
                "{when}, `snapshot({kind:?})` dio un fotograma que no cumple las invariantes de \
                 `Frame`: {error}"
            ));
        }
        if kind == SnapshotKind::Full && !frame.full {
            return self.fail(format!("{when}, `snapshot(Full)` dio un fotograma parcial"));
        }
        Ok(frame)
    }

    fn expect_replies(
        &self,
        replies: &[u8],
        expected: &[u8],
        context: &str,
    ) -> Result<(), ContractViolation> {
        if replies == expected {
            return Ok(());
        }
        self.fail(format!(
            "{context}. Se esperaba en `replies` {} y hay {}",
            show(expected),
            show(replies)
        ))
    }

    // --- Las respuestas ----------------------------------------------------

    fn reply_in_first_feed(&mut self) -> Result<(), ContractViolation> {
        let mut backend = self.backend_of(80, 24)?;
        let mut replies = Vec::new();
        self.feed(backend.as_mut(), CURSOR_QUERY, &mut replies)?;
        self.expect_replies(
            &replies,
            b"\x1b[1;1R",
            "el primer `feed` de un backend recién creado llevaba solo `ESC [ 6 n`, la consulta \
             de posición del cursor, y no se había pedido ningún fotograma",
        )
    }

    /// `replies` es una respuesta a la consulta de atributos del dispositivo,
    /// y nada más.
    fn expect_device_attributes(
        &self,
        replies: &[u8],
        context: &str,
    ) -> Result<(), ContractViolation> {
        if is_device_attributes(replies) {
            return Ok(());
        }
        self.fail(format!(
            "{context}. Se esperaba en `replies` una respuesta de la forma `ESC [ ? … c` y hay {}",
            show(replies)
        ))
    }

    fn device_attributes(&mut self) -> Result<(), ContractViolation> {
        let mut backend = self.backend_of(80, 24)?;
        let mut replies = Vec::new();
        self.feed(backend.as_mut(), b"\x1b[c", &mut replies)?;
        self.expect_device_attributes(
            &replies,
            "el primer `feed` de un backend recién creado llevaba solo `ESC [ c`, la consulta de \
             atributos del dispositivo, y no se había pedido ningún fotograma",
        )
    }

    fn reply_waits_for_last_byte(&mut self) -> Result<(), ContractViolation> {
        let mut backend = self.backend_of(80, 24)?;
        let mut replies = Vec::new();
        self.feed(backend.as_mut(), b"ab", &mut replies)?;
        for byte in CURSOR_QUERY {
            self.feed(backend.as_mut(), std::slice::from_ref(byte), &mut replies)?;
        }
        self.expect_replies(
            &replies,
            b"\x1b[1;3R",
            "la consulta `ESC [ 6 n` llegaba detrás de «ab», un byte por `feed`, y con su \
             último byte tiene que salir la respuesta",
        )
    }

    fn replies_in_order(&mut self) -> Result<(), ContractViolation> {
        let mut backend = self.backend_of(80, 24)?;
        let mut replies = Vec::new();
        self.feed(backend.as_mut(), b"ab\x1b[6ncd\x1b[6n", &mut replies)?;
        self.expect_replies(
            &replies,
            b"\x1b[1;3R\x1b[1;5R",
            "un solo `feed` llevaba «ab», una consulta de posición del cursor, «cd» y otra \
             consulta: las respuestas van en ese orden, y cada una con la posición del cursor en \
             el momento de su consulta",
        )
    }

    fn replies_are_appended(&mut self) -> Result<(), ContractViolation> {
        let mut backend = self.backend_of(80, 24)?;
        let mut replies = b"antes".to_vec();
        self.feed(backend.as_mut(), CURSOR_QUERY, &mut replies)?;
        self.expect_replies(
            &replies,
            b"antes\x1b[1;1R",
            "`replies` ya llevaba «antes» al llamar a `feed` con una consulta de posición del \
             cursor: la respuesta se añade al final y lo que había no se toca",
        )
    }

    fn nothing_arrives_later(&mut self) -> Result<(), ContractViolation> {
        let mut backend = self.backend_of(80, 24)?;
        let mut replies = Vec::new();
        self.feed(backend.as_mut(), CURSOR_QUERY, &mut replies)?;
        self.expect_replies(
            &replies,
            b"\x1b[1;1R",
            "un `feed` llevaba solo `ESC [ 6 n`, la consulta de posición del cursor",
        )?;
        // Aquí no se mira el fotograma: eso es de la otra regla.
        backend.snapshot(SnapshotKind::Full).map_err(|error| {
            self.violation(format!(
                "`snapshot(Full)` falló después de una consulta ya contestada: {error}"
            ))
        })?;
        let mut later = Vec::new();
        self.feed(backend.as_mut(), b"", &mut later)?;
        self.expect_nothing_later(&later, "se pidió un fotograma y se dio un `feed` vacío")?;
        backend.drain_events();
        self.feed(backend.as_mut(), b"x", &mut later)?;
        self.expect_nothing_later(
            &later,
            "se pidió un fotograma, se dio un `feed` vacío, se recogieron los eventos con \
             `drain_events` y se dio un `feed` con «x»",
        )
    }

    /// `later` es lo que dejaron en `replies` los `feed` posteriores a una
    /// consulta ya contestada: nada.
    fn expect_nothing_later(&self, later: &[u8], after: &str) -> Result<(), ContractViolation> {
        if later.is_empty() {
            return Ok(());
        }
        self.fail(format!(
            "una consulta de posición del cursor ya se había contestado en su `feed`. Después \
             {after}, y `replies` recibió {}. Una respuesta sale una sola vez, en el `feed` de \
             su consulta",
            show(later)
        ))
    }

    fn text_has_no_reply(&mut self) -> Result<(), ContractViolation> {
        let mut backend = self.backend_of(80, 24)?;
        let mut replies = Vec::new();
        self.feed(backend.as_mut(), b"hola\r\n", &mut replies)?;
        if replies.is_empty() {
            return Ok(());
        }
        self.fail(format!(
            "un `feed` con solo texto, «hola» y un salto de línea, dejó en `replies` {}",
            show(&replies)
        ))
    }

    fn replies_ignore_frames(&mut self) -> Result<(), ContractViolation> {
        let mut backend = self.backend_of(80, 24)?;
        let mut replies = Vec::new();
        self.feed(backend.as_mut(), b"ab", &mut replies)?;
        // Aquí tampoco se mira el fotograma.
        backend.snapshot(SnapshotKind::SinceLast).map_err(|error| {
            self.violation(format!(
                "`snapshot(SinceLast)` falló después de un `feed` con «ab»: {error}"
            ))
        })?;
        self.feed(backend.as_mut(), b"cd\x1b[6n", &mut replies)?;
        self.expect_replies(
            &replies,
            b"\x1b[1;5R",
            "se dio un `feed` con «ab», se pidió un fotograma y se dio otro `feed` con «cd» y \
             una consulta de posición del cursor: la respuesta sale en ese mismo `feed`, y con \
             la posición del cursor en el momento de la consulta, no la del fotograma",
        )?;
        let mut replies = Vec::new();
        self.feed(backend.as_mut(), b"\x1b[c", &mut replies)?;
        self.expect_device_attributes(
            &replies,
            "se dio un `feed` con «ab», se pidió un fotograma, se dio otro `feed` con «cd» y una \
             consulta de posición del cursor, y después otro con solo `ESC [ c`, la consulta de \
             atributos del dispositivo: su respuesta sale en ese mismo `feed`",
        )
    }

    fn replies_ignore_resizes(&mut self) -> Result<(), ContractViolation> {
        let bigger = self.grid(100, 30)?;

        // Sin los avisos de tamaño del modo 2048.
        let mut backend = self.backend_of(80, 24)?;
        let mut replies = Vec::new();
        self.resize(backend.as_mut(), bigger, "de 80x24 a 100x30")?;
        self.feed(backend.as_mut(), b"\x1b[2;3H\x1b[6n", &mut replies)?;
        self.expect_replies(
            &replies,
            b"\x1b[2;3R",
            "se cambió el tamaño de 80x24 a 100x30 con `resize`, sin que el programa hubiera \
             pedido los avisos de tamaño del modo 2048, y se dio un `feed` con `ESC [ 2 ; 3 H`, \
             que lleva el cursor a la fila 2, columna 3, y una consulta de posición del cursor: \
             en `replies` sale la respuesta a esa consulta y nada más",
        )?;

        // Con la consulta partida por un `resize`.
        let mut backend = self.backend_of(80, 24)?;
        let mut replies = Vec::new();
        self.feed(backend.as_mut(), b"\x1b[", &mut replies)?;
        self.resize(backend.as_mut(), bigger, "de 80x24 a 100x30")?;
        self.feed(backend.as_mut(), b"6n", &mut replies)?;
        self.expect_replies(
            &replies,
            b"\x1b[1;1R",
            "la consulta `ESC [ 6 n` llegaba partida en dos `feed`, uno con `ESC [` y otro con \
             `6 n`, con un `resize` de 80x24 a 100x30 entre los dos, y con su último byte tiene \
             que salir la respuesta",
        )?;

        // El programa pide los avisos de tamaño del modo 2048. Lo que el
        // backend conteste al pedirlos no se mira.
        let mut backend = self.backend_of(80, 24)?;
        let mut replies = Vec::new();
        self.feed(backend.as_mut(), b"\x1b[?2048h", &mut replies)?;
        replies.clear();
        self.resize(backend.as_mut(), bigger, "de 80x24 a 100x30")?;
        self.feed(backend.as_mut(), b"\x1b[2;3H\x1b[6n", &mut replies)?;
        self.expect_replies(
            &replies,
            b"\x1b[2;3R",
            "se pidieron los avisos de tamaño con `ESC [ ? 2048 h`, se cambió el tamaño de \
             80x24 a 100x30 con `resize` y se dio un `feed` con `ESC [ 2 ; 3 H`, que lleva el \
             cursor a la fila 2, columna 3, y una consulta de posición del cursor: en `replies` \
             sale la respuesta a esa consulta y nada más. El aviso de tamaño lo escribe quien \
             llama a `resize`: no sale más tarde por `replies`",
        )?;

        // Y un `resize` que no cambia el tamaño, con el modo puesto.
        replies.clear();
        self.resize(backend.as_mut(), bigger, "de 100x30 a 100x30")?;
        self.feed(backend.as_mut(), b"\x1b[4;5H\x1b[6n", &mut replies)?;
        self.expect_replies(
            &replies,
            b"\x1b[4;5R",
            "con los avisos de tamaño pedidos con `ESC [ ? 2048 h`, se llamó a `resize` con el \
             tamaño que ya había, 100x30, y se dio un `feed` con `ESC [ 4 ; 5 H` y una consulta \
             de posición del cursor: en `replies` sale la respuesta a esa consulta y nada más. \
             El aviso de tamaño lo escribe quien llama a `resize`, también cuando el tamaño no \
             cambia: no sale más tarde por `replies`",
        )
    }

    fn replies_in_the_alternate_screen(&mut self) -> Result<(), ContractViolation> {
        let mut backend = self.backend_of(80, 24)?;
        let mut replies = Vec::new();
        self.feed(
            backend.as_mut(),
            b"ab\x1b[?1049h\x1b[3;4H\x1b[6n",
            &mut replies,
        )?;
        self.expect_replies(
            &replies,
            b"\x1b[3;4R",
            "un `feed` llevaba «ab», `ESC [ ? 1049 h`, que pasa a la pantalla alternativa, \
             `ESC [ 3 ; 4 H`, que lleva el cursor a la fila 3, columna 4, y una consulta de \
             posición del cursor: la respuesta lleva la posición del cursor en la pantalla \
             alternativa",
        )?;
        let mut replies = Vec::new();
        self.feed(backend.as_mut(), b"\x1b[c", &mut replies)?;
        self.expect_device_attributes(
            &replies,
            "en la pantalla alternativa, un `feed` llevaba solo `ESC [ c`, la consulta de \
             atributos del dispositivo",
        )
    }

    // --- El fotograma ------------------------------------------------------

    /// Cambia el tamaño de `backend`. `change` dice de qué tamaño a cuál,
    /// para el mensaje.
    fn resize(
        &self,
        backend: &mut dyn TerminalBackend,
        size: GridSize,
        change: &str,
    ) -> Result<(), ContractViolation> {
        let cell = CellPixels::new(8, 16).map_err(|error| self.violation(error.to_string()))?;
        backend
            .resize(size, cell)
            .map_err(|error| self.violation(format!("`resize` {change} falló: {error}")))
    }

    /// Pide un fotograma al backend de `viewer` y lo suma a su pantalla, que
    /// devuelve.
    fn refresh<'v>(
        &self,
        viewer: &'v mut Viewer,
        kind: SnapshotKind,
        when: &str,
    ) -> Result<&'v Frame, ContractViolation> {
        let update = self.snapshot(viewer.backend.as_mut(), kind, when)?;
        self.sum(viewer, update, when)
    }

    /// Suma `update`, un fotograma del backend de `viewer`, a su pantalla,
    /// que devuelve.
    fn sum<'v>(
        &self,
        viewer: &'v mut Viewer,
        update: Frame,
        when: &str,
    ) -> Result<&'v Frame, ContractViolation> {
        match viewer.screen.take() {
            None if update.full => Ok(viewer.screen.insert(update)),
            None => self.fail(format!(
                "{when}, el primer `snapshot(SinceLast)` tiene que ser completo, porque no hay \
                 un fotograma anterior al que sumarlo, y es parcial"
            )),
            Some(mut screen) => {
                if let Err(error) = screen.apply(update) {
                    return self.fail(format!(
                        "{when}, el fotograma de `snapshot(SinceLast)` no se puede aplicar sobre \
                         el anterior: {error}"
                    ));
                }
                Ok(viewer.screen.insert(screen))
            }
        }
    }

    /// El fotograma que sigue a un `resize` que cambia el tamaño, pedido con
    /// `SinceLast`: tiene que ser completo.
    fn full_after_resize(
        &self,
        backend: &mut dyn TerminalBackend,
        when: &str,
    ) -> Result<Frame, ContractViolation> {
        let frame = self.snapshot(backend, SnapshotKind::SinceLast, when)?;
        if frame.full {
            return Ok(frame);
        }
        self.fail(format!(
            "{when}, `snapshot(SinceLast)` tiene que ser completo, porque las filas del tamaño \
             anterior ya no valen, y es parcial"
        ))
    }

    /// Las primeras filas del fotograma tienen los textos de `expected`, sin
    /// contar los espacios del final, y las demás están vacías.
    fn expect_rows(
        &self,
        frame: &Frame,
        expected: &[&str],
        when: &str,
    ) -> Result<(), ContractViolation> {
        for (index, row) in frame.rows.iter().enumerate() {
            let text = row.text();
            let text = text.trim_end();
            let wanted = expected.get(index).copied().unwrap_or("");
            if text != wanted {
                return self.fail(format!(
                    "{when}, la fila {} del fotograma tiene que ser {wanted:?} y es {text:?}",
                    row.y
                ));
            }
        }
        Ok(())
    }

    fn expect_cursor(
        &self,
        frame: &Frame,
        x: u16,
        y: u16,
        when: &str,
    ) -> Result<(), ContractViolation> {
        if (frame.cursor.x, frame.cursor.y) == (x, y) {
            return Ok(());
        }
        self.fail(format!(
            "{when}, el cursor tiene que estar en la fila {y}, columna {x}, y el fotograma lo \
             pone en la fila {}, columna {}",
            frame.cursor.y, frame.cursor.x
        ))
    }

    /// `line_bounds()` dice lo mismo que las líneas del fotograma que se
    /// acaba de pedir.
    fn expect_bounds(
        &self,
        backend: &dyn TerminalBackend,
        frame: &Frame,
        when: &str,
    ) -> Result<(), ContractViolation> {
        let bounds = backend.line_bounds();
        if bounds == frame.lines {
            return Ok(());
        }
        self.fail(format!(
            "{when}, `line_bounds()` dice que se conservan las líneas de la {} a la {}, y el \
             fotograma, de la {} a la {}",
            bounds.first, bounds.last, frame.lines.first, frame.lines.last
        ))
    }

    fn fresh_backend(&mut self) -> Result<(), ContractViolation> {
        let size = self.grid(20, 5)?;
        let mut viewer = Viewer::new(self.backend(size)?);
        let when = "en un backend recién creado de 20x5, sin ningún `feed`";
        // Que el primero sea completo lo exige `refresh`.
        let frame = self
            .refresh(&mut viewer, SnapshotKind::SinceLast, when)?
            .clone();
        if frame.size != size {
            return self.fail(format!(
                "{when}, el fotograma dice que su tamaño es {}",
                frame.size
            ));
        }
        self.expect_rows(&frame, &[], when)?;
        self.expect_cursor(&frame, 0, 0, when)?;
        if frame.sync_held {
            return self.fail(format!(
                "{when}, el fotograma dice que hay una retención de salida sincronizada"
            ));
        }
        if (frame.top_line, frame.lines.first, frame.lines.last) != (0, 0, 4) {
            return self.fail(format!(
                "{when}, la fila 0 es la línea 0 y se conservan las líneas de la 0 a la 4; el \
                 fotograma dice que su fila 0 es la línea {} y que se conservan de la {} a la {}",
                frame.top_line, frame.lines.first, frame.lines.last
            ));
        }
        self.expect_bounds(viewer.backend.as_ref(), &frame, when)
    }

    fn plain_text(&mut self) -> Result<(), ContractViolation> {
        let mut backend = self.backend_of(20, 5)?;
        let mut replies = Vec::new();

        self.feed(backend.as_mut(), b"hola", &mut replies)?;
        let when = "tras un `feed` con «hola» en un backend recién creado de 20x5";
        let frame = self.snapshot(backend.as_mut(), SnapshotKind::Full, when)?;
        self.expect_rows(&frame, &["hola"], when)?;
        self.expect_cursor(&frame, 4, 0, when)?;

        self.feed(backend.as_mut(), b"\r\nmundo", &mut replies)?;
        let when = "tras un `feed` con «hola», un fotograma, y otro `feed` con un salto de \
                    línea y «mundo»";
        let frame = self.snapshot(backend.as_mut(), SnapshotKind::Full, when)?;
        self.expect_rows(&frame, &["hola", "mundo"], when)?;
        self.expect_cursor(&frame, 5, 1, when)
    }

    fn scroll_numbering(&mut self) -> Result<(), ContractViolation> {
        let mut backend = self.backend_of(20, 5)?;
        let mut replies = Vec::new();
        self.feed(
            backend.as_mut(),
            b"1\r\n2\r\n3\r\n4\r\n5\r\n6\r\n7\r\n8",
            &mut replies,
        )?;
        let when = "tras un `feed` con ocho líneas, de «1» a «8», en un backend de 20x5";
        let frame = self.snapshot(backend.as_mut(), SnapshotKind::Full, when)?;
        self.expect_rows(&frame, &["4", "5", "6", "7", "8"], when)?;
        if (frame.top_line, frame.lines.last) != (3, 7) {
            return self.fail(format!(
                "{when}, han salido tres líneas por arriba: la fila 0 es la línea 3 y la última \
                 línea es la 7. El fotograma dice que su fila 0 es la línea {} y que la última \
                 es la {}",
                frame.top_line, frame.lines.last
            ));
        }
        self.expect_bounds(backend.as_ref(), &frame, when)
    }

    /// Entre dos fotogramas puede haber más de un `feed`: el parcial trae lo
    /// que cambió en todos.
    fn several_feeds_per_frame(&mut self) -> Result<(), ContractViolation> {
        let mut viewer = Viewer::new(self.backend_of(20, 5)?);
        let mut replies = Vec::new();
        self.refresh(
            &mut viewer,
            SnapshotKind::SinceLast,
            "en un backend recién creado de 20x5, sin ningún `feed`",
        )?;
        self.feed(viewer.backend.as_mut(), b"uno\r\n", &mut replies)?;
        self.feed(viewer.backend.as_mut(), b"\ndos", &mut replies)?;
        let when = "tras un fotograma, un `feed` con «uno» y un salto de línea, otro `feed` con \
                    un salto de línea y «dos», y un solo `snapshot(SinceLast)` sumado al \
                    fotograma anterior";
        let screen = self.refresh(&mut viewer, SnapshotKind::SinceLast, when)?;
        self.expect_rows(screen, &["uno", "", "dos"], when)
    }

    /// «El último `snapshot`» es el último de cualquier tipo: el parcial que
    /// sigue a un completo trae lo que cambió desde ese completo.
    fn partial_after_full(&mut self) -> Result<(), ContractViolation> {
        let mut viewer = Viewer::new(self.backend_of(20, 5)?);
        let mut replies = Vec::new();
        self.feed(viewer.backend.as_mut(), b"uno", &mut replies)?;
        self.refresh(
            &mut viewer,
            SnapshotKind::Full,
            "tras un `feed` con «uno» en un backend recién creado de 20x5",
        )?;
        self.feed(viewer.backend.as_mut(), b"\r\ndos", &mut replies)?;
        let when = "tras un `feed` con «uno», un `snapshot(Full)`, otro `feed` con un salto de \
                    línea y «dos», y un `snapshot(SinceLast)` sumado al completo";
        let screen = self.refresh(&mut viewer, SnapshotKind::SinceLast, when)?;
        self.expect_rows(screen, &["uno", "dos"], when)
    }

    fn after_resize(&mut self) -> Result<(), ContractViolation> {
        let mut viewer = Viewer::new(self.backend_of(20, 5)?);
        let mut replies = Vec::new();
        self.feed(viewer.backend.as_mut(), b"hola", &mut replies)?;
        self.refresh(
            &mut viewer,
            SnapshotKind::Full,
            "tras un `feed` con «hola» en un backend de 20x5",
        )?;

        let bigger = self.grid(30, 8)?;
        self.resize(viewer.backend.as_mut(), bigger, "de 20x5 a 30x8")?;
        let when = "tras un `feed` con «hola», un fotograma y un `resize` de 20x5 a 30x8";
        let frame = self.full_after_resize(viewer.backend.as_mut(), when)?;
        if frame.size != bigger {
            return self.fail(format!(
                "{when}, el fotograma dice que su tamaño es {}",
                frame.size
            ));
        }
        self.expect_rows(&frame, &["hola"], when)?;
        self.expect_bounds(viewer.backend.as_ref(), &frame, when)?;
        viewer.screen = Some(frame);

        // Se escribe en una fila que ya había y en una de las que añadió el
        // cambio de tamaño.
        self.feed(viewer.backend.as_mut(), b"x\x1b[7;1Hnueva", &mut replies)?;
        let when = "tras un `resize` de 20x5 a 30x8, un fotograma y un `feed` con «x» y, en la \
                    fila 6, que antes del `resize` no existía, «nueva»";
        let summed = self
            .refresh(&mut viewer, SnapshotKind::SinceLast, when)?
            .clone();
        let full = self.snapshot(viewer.backend.as_mut(), SnapshotKind::Full, when)?;
        self.expect_rows(&full, &["holax", "", "", "", "", "", "nueva"], when)?;
        match difference(&full, &summed) {
            None => Ok(()),
            Some(difference) => self.fail(format!(
                "{when}, el fotograma de `snapshot(SinceLast)`, aplicado sobre el anterior, no \
                 da lo mismo que el `snapshot(Full)` pedido justo después. {difference}"
            )),
        }
    }

    /// Tras un `resize` que encoge, el fotograma también sale completo, y es
    /// el mismo que da un backend al que no se le pidió ninguno por el camino.
    /// Qué queda en la pantalla al encoger lo decide cada núcleo, y aquí no se
    /// mira.
    fn after_shrinking_resize(&mut self) -> Result<(), ContractViolation> {
        let smaller = self.grid(10, 3)?;
        let mut replies = Vec::new();

        let mut reference = self.backend_of(20, 5)?;
        self.feed(reference.as_mut(), b"uno\r\ndos\r\ntres", &mut replies)?;
        self.resize(reference.as_mut(), smaller, "de 20x5 a 10x3")?;
        let expected = self.snapshot(
            reference.as_mut(),
            SnapshotKind::Full,
            "tras un `feed` con «uno», «dos» y «tres» en tres líneas y un `resize` de 20x5 a \
             10x3, sin haber pedido antes ningún fotograma",
        )?;

        let mut backend = self.backend_of(20, 5)?;
        self.feed(backend.as_mut(), b"uno\r\ndos", &mut replies)?;
        self.snapshot(
            backend.as_mut(),
            SnapshotKind::Full,
            "tras un `feed` con «uno» y «dos» en dos líneas en un backend de 20x5",
        )?;
        self.feed(backend.as_mut(), b"\r\ntres", &mut replies)?;
        self.resize(backend.as_mut(), smaller, "de 20x5 a 10x3")?;
        let when = "tras un `feed` con «uno» y «dos» en dos líneas, un fotograma, otro `feed` \
                    con «tres» en la tercera y un `resize` de 20x5 a 10x3";
        let frame = self.full_after_resize(backend.as_mut(), when)?;
        if let Some(difference) = difference(&expected, &frame) {
            return self.fail(format!(
                "{when}, `snapshot(SinceLast)` no da lo mismo que un backend nuevo que recibe \
                 los mismos bytes y el mismo `resize` sin que se le pida ningún fotograma por \
                 el camino. {difference}"
            ));
        }
        self.expect_bounds(backend.as_ref(), &frame, when)
    }

    /// Da a un backend nuevo los pasos de `sequence`, suma sus fotogramas y,
    /// en cada uno, los compara con un backend nuevo que recibe los mismos
    /// `feed` y `resize` sin que se le pida ningún fotograma.
    fn sequence(&mut self, sequence: &Sequence) -> Result<(), ContractViolation> {
        let start = self.grid(sequence.cols, sequence.rows)?;
        let mut viewer = Viewer::new(self.backend(start)?);
        let mut replies = Vec::new();
        let mut size = start;
        // El tamaño del último fotograma. Si el de ahora es otro, el
        // siguiente tiene que ser completo; si es el mismo, aunque haya
        // cambiado por el camino, puede ser parcial, y entonces lo que cuenta
        // es que la suma dé lo mismo que la referencia.
        let mut frame_size = None;
        // Lo hecho hasta ahora, para los mensajes.
        let mut done = Vec::new();
        for (index, step) in sequence.steps.iter().enumerate() {
            match *step {
                Step::Feed(bytes) => {
                    self.feed(viewer.backend.as_mut(), bytes, &mut replies)?;
                    done.push(format!("un `feed` con {}", show(bytes)));
                }
                Step::Resize(cols, rows) => {
                    let new = self.grid(cols, rows)?;
                    let change = format!("de {size} a {new}");
                    self.resize(viewer.backend.as_mut(), new, &change)?;
                    done.push(format!("un `resize` {change}"));
                    size = new;
                }
                Step::Frame => {
                    let after = if done.is_empty() {
                        "sin nada antes".to_owned()
                    } else {
                        format!("tras {}", listed(&done))
                    };
                    let when = format!(
                        "secuencia «{}», con un backend de {start}, {after}",
                        sequence.name
                    );
                    let update =
                        self.snapshot(viewer.backend.as_mut(), SnapshotKind::SinceLast, &when)?;
                    if let Some(previous) = frame_size
                        && previous != size
                        && !update.full
                    {
                        return self.fail(format!(
                            "{when}, `snapshot(SinceLast)` tiene que ser completo, porque el \
                             tamaño ya no es el del fotograma anterior, {previous}, y es parcial"
                        ));
                    }
                    frame_size = Some(size);
                    let screen = self.sum(&mut viewer, update, &when)?;
                    let before = sequence.steps.get(..index).unwrap_or_default();
                    let expected = self.replay(start, before, &when)?;
                    if let Some(difference) = difference(&expected, screen) {
                        return self.fail(format!(
                            "{when}, lo que suman los fotogramas de `snapshot(SinceLast)` no da \
                             lo mismo que un backend nuevo que recibe los mismos `feed` y los \
                             mismos `resize` sin que se le pida ningún fotograma por el camino. \
                             {difference}"
                        ));
                    }
                    done.push("un fotograma".to_owned());
                }
            }
        }
        Ok(())
    }

    /// El `snapshot(Full)` de un backend nuevo de tamaño `start` al que se le
    /// dan los `feed` y los `resize` de `steps`, sin pedirle ningún
    /// fotograma por el camino.
    fn replay(
        &mut self,
        start: GridSize,
        steps: &[Step],
        when: &str,
    ) -> Result<Frame, ContractViolation> {
        let mut backend = self.backend(start)?;
        let mut replies = Vec::new();
        let mut size = start;
        for step in steps {
            match *step {
                Step::Feed(bytes) => self.feed(backend.as_mut(), bytes, &mut replies)?,
                Step::Resize(cols, rows) => {
                    let new = self.grid(cols, rows)?;
                    self.resize(backend.as_mut(), new, &format!("de {size} a {new}"))?;
                    size = new;
                }
                Step::Frame => {}
            }
        }
        self.snapshot(
            backend.as_mut(),
            SnapshotKind::Full,
            &format!(
                "{when}, en el backend nuevo que recibe los mismos `feed` y los mismos `resize` \
                 sin que se le pida ningún fotograma"
            ),
        )
    }

    /// Lo que la app hace con un backend entre un `feed` y el fotograma
    /// siguiente, y que no cambia lo que se ve: recoger los eventos, leer las
    /// líneas y el texto de la última, y codificar una tecla.
    fn between_feed_and_frame(
        &self,
        backend: &mut dyn TerminalBackend,
        when: &str,
    ) -> Result<(), ContractViolation> {
        backend.drain_events();
        let bounds = backend.line_bounds();
        backend.scrollback_text(LineRange::new(bounds.last, bounds.last.saturating_add(1)));
        let enter = InputEvent::Key(KeyEvent {
            key: Key::Enter,
            mods: Modifiers::NONE,
            consumed_mods: Modifiers::NONE,
            text: None,
            unshifted: None,
            action: KeyAction::Press,
            physical: None,
        });
        backend
            .encode_input(&enter, &mut Vec::new())
            .map_err(|error| {
                self.violation(format!(
                    "{when}, `encode_input` falló con la tecla Intro: {error}"
                ))
            })
    }

    fn script(
        &mut self,
        name: &str,
        size: GridSize,
        chunks: &[&[u8]],
    ) -> Result<(), ContractViolation> {
        let label = if name.is_empty() {
            format!("con un backend de {size}, ")
        } else {
            format!("guion «{name}», con un backend de {size}, ")
        };
        let mut stepped = self.backend(size)?;
        let mut partials = Viewer::new(self.backend(size)?);
        let mut batched = Viewer::new(self.backend(size)?);
        let mut mixed = Viewer::new(self.backend(size)?);
        let mut fed = Vec::new();
        let mut replies = Vec::new();

        // El de varios trozos por fotograma pide el primero antes de recibir
        // nada, para que los siguientes sean parciales.
        self.refresh(
            &mut batched,
            SnapshotKind::SinceLast,
            &format!("{label}antes del primer trozo"),
        )?;

        for (index, chunk) in chunks.iter().enumerate() {
            fed.extend_from_slice(chunk);
            let when = format!(
                "{label}tras el trozo {} de {}, que es {}",
                index + 1,
                chunks.len(),
                show(chunk)
            );

            let mut fresh = self.backend(size)?;
            self.feed(fresh.as_mut(), &fed, &mut replies)?;
            let expected = self.snapshot(fresh.as_mut(), SnapshotKind::Full, &when)?;

            self.feed(stepped.as_mut(), chunk, &mut replies)?;
            let full = self.snapshot(stepped.as_mut(), SnapshotKind::Full, &when)?;
            if let Some(difference) = difference(&expected, &full) {
                return self.fail(format!(
                    "{when}, el backend al que se le pidió un `snapshot(Full)` después de cada \
                     trozo no da lo mismo que uno nuevo que recibe los mismos bytes en un solo \
                     `feed`. {difference}"
                ));
            }

            self.feed(partials.backend.as_mut(), chunk, &mut replies)?;
            self.between_feed_and_frame(partials.backend.as_mut(), &when)?;
            let screen = self.refresh(&mut partials, SnapshotKind::SinceLast, &when)?;
            if let Some(difference) = difference(&expected, screen) {
                return self.fail(format!(
                    "{when}, los fotogramas de `snapshot(SinceLast)`, aplicados uno sobre otro, \
                     no dan lo mismo que un backend nuevo que recibe los mismos bytes en un solo \
                     `feed` (antes de cada fotograma se recogieron los eventos con \
                     `drain_events`, se leyeron las líneas con `line_bounds` y \
                     `scrollback_text` y se codificó una tecla con `encode_input`). \
                     {difference}"
                ));
            }

            // Tras el segundo trozo, el quinto, el séptimo, el décimo… y tras
            // el último.
            self.feed(batched.backend.as_mut(), chunk, &mut replies)?;
            if matches!(index % 5, 1 | 4) || index + 1 == chunks.len() {
                let screen = self.refresh(&mut batched, SnapshotKind::SinceLast, &when)?;
                if let Some(difference) = difference(&expected, screen) {
                    return self.fail(format!(
                        "{when}, el backend al que se le pide un `snapshot(SinceLast)` cada dos \
                         o tres trozos, y no tras cada uno, no da lo mismo que uno nuevo que \
                         recibe los mismos bytes en un solo `feed`. {difference}"
                    ));
                }
            }

            self.feed(mixed.backend.as_mut(), chunk, &mut replies)?;
            let kind = if index % 2 == 0 {
                SnapshotKind::Full
            } else {
                SnapshotKind::SinceLast
            };
            let screen = self.refresh(&mut mixed, kind, &when)?;
            if let Some(difference) = difference(&expected, screen) {
                return self.fail(format!(
                    "{when}, el backend al que se le pide un `snapshot(Full)` tras un trozo y \
                     un `snapshot(SinceLast)` tras el siguiente no da lo mismo que uno nuevo \
                     que recibe los mismos bytes en un solo `feed`. {difference}"
                ));
            }
        }

        Ok(())
    }

    // --- La hora -----------------------------------------------------------

    /// La hora t0 + `ms` milisegundos.
    fn at(&self, t0: Instant, ms: u64) -> Result<Instant, ContractViolation> {
        t0.checked_add(Duration::from_millis(ms)).ok_or_else(|| {
            self.violation(format!(
                "no se pueden sumar {ms} ms a la hora de origen para comprobarla"
            ))
        })
    }

    /// Da a `backend` la hora t0 + `ms` milisegundos.
    fn tick(
        &self,
        backend: &mut dyn TerminalBackend,
        t0: Instant,
        ms: u64,
    ) -> Result<(), ContractViolation> {
        backend.tick(self.at(t0, ms)?);
        Ok(())
    }

    /// `next_deadline()` da t0 + `expected` milisegundos, o `None`.
    fn expect_deadline(
        &self,
        backend: &dyn TerminalBackend,
        t0: Instant,
        expected: Option<u64>,
        when: &str,
    ) -> Result<(), ContractViolation> {
        let expected = expected.map(|ms| self.at(t0, ms)).transpose()?;
        let got = backend.next_deadline();
        if got == expected {
            return Ok(());
        }
        self.fail(format!(
            "{when}, `next_deadline()` tiene que dar {} y da {}",
            show_deadline(t0, expected),
            show_deadline(t0, got)
        ))
    }

    /// El fotograma dice que hay una retención de salida sincronizada, o que
    /// no la hay.
    fn expect_held(&self, frame: &Frame, held: bool, when: &str) -> Result<(), ContractViolation> {
        match (frame.sync_held, held) {
            (true, true) | (false, false) => Ok(()),
            (false, true) => self.fail(format!(
                "{when}, el fotograma tiene que decir que hay una retención de salida \
                 sincronizada (`sync_held`), y no lo dice"
            )),
            (true, false) => self.fail(format!(
                "{when}, el fotograma dice que hay una retención de salida sincronizada \
                 (`sync_held`), y no tiene que haberla"
            )),
        }
    }

    /// `got` es lo mismo que `expected` para quien pinta.
    fn expect_same(
        &self,
        expected: &Frame,
        got: &Frame,
        what: &str,
        when: &str,
    ) -> Result<(), ContractViolation> {
        match difference(expected, got) {
            None => Ok(()),
            Some(difference) => self.fail(format!("{when}, {what}. {difference}")),
        }
    }

    /// El `snapshot(Full)` de un backend nuevo de tamaño `size`, sin hora, que
    /// recibe `bytes` en un solo `feed`, con el modo 2026 y la retención como
    /// se piden. `bytes` no lleva el modo 2026: la retención se comprueba con
    /// el backend que se mira, no con el de referencia.
    fn reference(
        &mut self,
        size: GridSize,
        bytes: &[u8],
        sync_output: bool,
        sync_held: bool,
        when: &str,
    ) -> Result<Frame, ContractViolation> {
        let mut backend = self.backend(size)?;
        self.feed(backend.as_mut(), bytes, &mut Vec::new())?;
        let mut frame = self.snapshot(
            backend.as_mut(),
            SnapshotKind::Full,
            &format!(
                "{when}, en el backend nuevo que recibe {} en un solo `feed`",
                show(bytes)
            ),
        )?;
        frame.modes.sync_output = sync_output;
        frame.sync_held = sync_held;
        Ok(frame)
    }

    /// Da a `timed` la hora siguiente, 5 ms después de la anterior, y le da
    /// `bytes` con un `feed`.
    fn timed_feed(
        &self,
        timed: &mut Timed,
        bytes: &[u8],
        replies: &mut Vec<u8>,
    ) -> Result<(), ContractViolation> {
        timed.ms += 5;
        self.tick(timed.viewer.backend.as_mut(), timed.t0, timed.ms)?;
        self.feed(timed.viewer.backend.as_mut(), bytes, replies)
    }

    /// Pide un fotograma con `SinceLast`, comprueba lo que dice de la
    /// retención y lo suma a la pantalla de `timed`, que devuelve.
    fn timed_frame(
        &self,
        timed: &mut Timed,
        held: bool,
        when: &str,
    ) -> Result<Frame, ContractViolation> {
        let update = self.snapshot(timed.viewer.backend.as_mut(), SnapshotKind::SinceLast, when)?;
        self.expect_held(&update, held, when)?;
        Ok(self.sum(&mut timed.viewer, update, when)?.clone())
    }

    // --- La retención de la salida sincronizada ----------------------------

    fn hold_freezes_frames(&mut self, t0: Instant) -> Result<(), ContractViolation> {
        let size = self.grid(20, 5)?;
        let mut timed = Timed::new(self.backend(size)?, t0);
        let mut replies = Vec::new();
        self.timed_feed(&mut timed, b"uno", &mut replies)?;
        let when = "tras un `feed` con «uno» en un backend recién creado de 20x5";
        let before = self.timed_frame(&mut timed, false, when)?;

        let hold: &[u8] =
            b"\x1b[?2026h\x1b[?25l\x1b]2;durante\x07\r\ndos\r\ntres\r\ncuatro\r\ncinco\r\nseis";
        self.timed_feed(&mut timed, hold, &mut replies)?;
        let when = format!(
            "{when}, un fotograma y un `feed` con {}, que abre una retención, oculta el cursor, \
             cambia el título, escribe y desplaza la pantalla",
            show(hold)
        );
        let screen = self.timed_frame(&mut timed, true, &when)?;
        let mut expected = before;
        expected.sync_held = true;
        expected.modes.sync_output = true;
        self.expect_same(
            &expected,
            &screen,
            "lo que suman los fotogramas de `snapshot(SinceLast)` tiene que ser el último \
             fotograma de antes de la retención, con `sync_held` y con los modos al día, el 2026 \
             incluido",
            &when,
        )?;

        let when = format!("{when}, y después `snapshot(Full)`");
        let full = self.snapshot(timed.viewer.backend.as_mut(), SnapshotKind::Full, &when)?;
        self.expect_same(
            &expected,
            &full,
            "el fotograma tiene que traer las filas del último fotograma de antes de la \
             retención, con `sync_held` y con los modos al día",
            &when,
        )
    }

    fn replies_during_hold(&mut self, t0: Instant) -> Result<(), ContractViolation> {
        let mut backend = self.backend_of(80, 24)?;
        let mut replies = Vec::new();
        self.tick(backend.as_mut(), t0, 5)?;
        let bytes: &[u8] = b"\x1b[?2026hab\x1b[6n";
        self.feed(backend.as_mut(), bytes, &mut replies)?;
        self.expect_replies(
            &replies,
            b"\x1b[1;3R",
            &format!(
                "un `feed` con {}, que abre una retención de salida sincronizada, escribe «ab» \
                 y consulta la posición del cursor, en un backend recién creado de 80x24 que \
                 ha recibido la hora, tiene que dejar la respuesta en `replies`, con la \
                 posición de ese momento, aunque la retención siga abierta",
                show(bytes)
            ),
        )?;

        // Con un fotograma entregado antes, la posición del fotograma
        // congelado no es la de ahora.
        let mut backend = self.backend_of(80, 24)?;
        let mut replies = Vec::new();
        self.tick(backend.as_mut(), t0, 5)?;
        self.feed(backend.as_mut(), b"uno", &mut replies)?;
        let when = "en un backend recién creado de 80x24 que ha recibido la hora, tras un `feed` \
                    con «uno»";
        self.snapshot(backend.as_mut(), SnapshotKind::SinceLast, when)?;
        self.tick(backend.as_mut(), t0, 10)?;
        let bytes: &[u8] = b"\x1b[?2026h\r\nab\x1b[6n";
        self.feed(backend.as_mut(), bytes, &mut replies)?;
        self.expect_replies(
            &replies,
            b"\x1b[2;3R",
            &format!(
                "{when}, un fotograma y un `feed` con {}, que abre una retención de salida \
                 sincronizada, baja de línea, escribe «ab» y consulta la posición del cursor, \
                 tiene que dejar la respuesta en `replies`, con la posición de ese momento y no \
                 la del último fotograma, aunque la retención siga abierta",
                show(bytes)
            ),
        )
    }

    /// Con `with_full`, durante la retención se pide también un
    /// `snapshot(Full)`, que no tiene que dar por entregado lo retenido.
    fn close_delivers_everything(
        &mut self,
        t0: Instant,
        with_full: bool,
    ) -> Result<(), ContractViolation> {
        let size = self.grid(20, 5)?;
        let mut timed = Timed::new(self.backend(size)?, t0);
        let mut replies = Vec::new();
        self.timed_feed(&mut timed, b"uno", &mut replies)?;
        let mut when = "en un backend recién creado de 20x5, tras un `feed` con «uno»".to_owned();
        self.timed_frame(&mut timed, false, &when)?;

        let open: &[u8] = b"\x1b[?2026h\r\ndos";
        self.timed_feed(&mut timed, open, &mut replies)?;
        when = format!(
            "{when}, un fotograma y un `feed` con {}, que abre una retención",
            show(open)
        );
        self.timed_frame(&mut timed, true, &when)?;
        let held_frames = if with_full {
            let full_when = format!("{when}, un fotograma y `snapshot(Full)`");
            let full = self.snapshot(
                timed.viewer.backend.as_mut(),
                SnapshotKind::Full,
                &full_when,
            )?;
            self.expect_held(&full, true, &full_when)?;
            self.sum(&mut timed.viewer, full, &full_when)?;
            "un fotograma con `snapshot(SinceLast)`, otro con `snapshot(Full)`"
        } else {
            "un fotograma"
        };

        let close: &[u8] = b"\x1b[?2026l\r\ntres";
        self.timed_feed(&mut timed, close, &mut replies)?;
        when = format!(
            "{when}, {held_frames} y un `feed` con {}, que la cierra",
            show(close)
        );
        let screen = self.timed_frame(&mut timed, false, &when)?;
        let expected = self.reference(size, b"uno\r\ndos\r\ntres", false, false, &when)?;
        self.expect_same(
            &expected,
            &screen,
            "lo que suman los fotogramas de `snapshot(SinceLast)` tiene que traer todo lo \
             alimentado, también lo que llegó durante la retención, como un backend nuevo que \
             recibe el mismo texto sin retención",
            &when,
        )
    }

    /// Una retención que se abre y se cierra en un mismo `feed`, que es como
    /// la usan los programas, no retiene nada.
    fn open_and_close_in_one_feed(&mut self, t0: Instant) -> Result<(), ContractViolation> {
        let size = self.grid(20, 5)?;
        let mut timed = Timed::new(self.backend(size)?, t0);
        let mut replies = Vec::new();
        self.timed_feed(&mut timed, b"uno", &mut replies)?;
        let when = "en un backend recién creado de 20x5, tras un `feed` con «uno»";
        self.timed_frame(&mut timed, false, when)?;

        let update: &[u8] = b"\x1b[?2026h\r\ndos\r\ntres\r\ncuatro\r\ncinco\r\nseis\x1b[?2026l";
        self.timed_feed(&mut timed, update, &mut replies)?;
        let when = format!(
            "{when}, un fotograma y un `feed` con {}, que abre una retención, escribe, desplaza \
             la pantalla y la cierra",
            show(update)
        );
        let screen = self.timed_frame(&mut timed, false, &when)?;
        let expected = self.reference(
            size,
            b"uno\r\ndos\r\ntres\r\ncuatro\r\ncinco\r\nseis",
            false,
            false,
            &when,
        )?;
        self.expect_same(
            &expected,
            &screen,
            "lo que suman los fotogramas de `snapshot(SinceLast)` tiene que traer todo lo \
             alimentado, como un backend nuevo que recibe el mismo texto sin retención",
            &when,
        )
    }

    fn reopened_in_the_same_feed(&mut self, t0: Instant) -> Result<(), ContractViolation> {
        let size = self.grid(20, 5)?;
        let mut timed = Timed::new(self.backend(size)?, t0);
        let mut replies = Vec::new();
        self.timed_feed(&mut timed, b"a", &mut replies)?;
        let mut when = "en un backend recién creado de 20x5, tras un `feed` con «a»".to_owned();
        let before = self.timed_frame(&mut timed, false, &when)?;

        let reopen: &[u8] = b"\x1b[?2026hb\x1b[?2026lc\x1b[?2026hd";
        self.timed_feed(&mut timed, reopen, &mut replies)?;
        when = format!(
            "{when}, un fotograma y un `feed` con {}, que abre una retención, la cierra y abre \
             otra",
            show(reopen)
        );
        let screen = self.timed_frame(&mut timed, true, &when)?;
        let mut expected = before;
        expected.sync_held = true;
        expected.modes.sync_output = true;
        self.expect_same(
            &expected,
            &screen,
            "lo que suman los fotogramas tiene que ser el último de antes de la retención",
            &when,
        )?;

        let close: &[u8] = b"\x1b[?2026l";
        self.timed_feed(&mut timed, close, &mut replies)?;
        when = format!("{when}, un fotograma y un `feed` con {}", show(close));
        let screen = self.timed_frame(&mut timed, false, &when)?;
        let expected = self.reference(size, b"abcd", false, false, &when)?;
        self.expect_same(
            &expected,
            &screen,
            "lo que suman los fotogramas tiene que traer todo lo alimentado",
            &when,
        )?;

        let again: &[u8] = b"\x1b[?2026he";
        self.timed_feed(&mut timed, again, &mut replies)?;
        when = format!(
            "{when}, un fotograma y un `feed` con {}, que abre otra retención",
            show(again)
        );
        let held = self.timed_frame(&mut timed, true, &when)?;
        let mut expected = screen;
        expected.sync_held = true;
        expected.modes.sync_output = true;
        self.expect_same(
            &expected,
            &held,
            "lo que suman los fotogramas tiene que ser el último de antes de la retención",
            &when,
        )
    }

    fn hold_before_first_frame(&mut self, t0: Instant) -> Result<(), ContractViolation> {
        let size = self.grid(20, 5)?;
        let mut timed = Timed::new(self.backend(size)?, t0);
        let mut replies = Vec::new();
        let open: &[u8] = b"\x1b[?2026hhola";
        self.timed_feed(&mut timed, open, &mut replies)?;
        let when = format!(
            "en un backend recién creado de 20x5, tras un `feed` con {}, que abre una \
             retención antes del primer fotograma",
            show(open)
        );
        // Que el primero sea completo lo exige `sum`.
        let first = self.timed_frame(&mut timed, true, &when)?;
        let expected = self.reference(size, b"hola", true, true, &when)?;
        self.expect_same(
            &expected,
            &first,
            "el primer fotograma tiene que traer lo alimentado, porque no hay uno anterior que \
             repetir, con `sync_held`",
            &when,
        )?;

        self.timed_feed(&mut timed, b" mundo", &mut replies)?;
        let when = format!("{when}, el primer fotograma y un `feed` con « mundo»");
        let screen = self.timed_frame(&mut timed, true, &when)?;
        self.expect_same(
            &first,
            &screen,
            "lo que suman los fotogramas tiene que seguir siendo el primero",
            &when,
        )
    }

    fn resize_ends_hold(&mut self, t0: Instant) -> Result<(), ContractViolation> {
        let start = self.grid(20, 5)?;
        let mut timed = Timed::new(self.backend(start)?, t0);
        let mut replies = Vec::new();
        self.timed_feed(&mut timed, b"uno", &mut replies)?;
        let mut when = "en un backend recién creado de 20x5, tras un `feed` con «uno»".to_owned();
        self.timed_frame(&mut timed, false, &when)?;

        let open: &[u8] = b"\x1b[?2026h\r\ndos";
        self.timed_feed(&mut timed, open, &mut replies)?;
        when = format!(
            "{when}, un fotograma y un `feed` con {}, que abre una retención",
            show(open)
        );
        let frozen = self.timed_frame(&mut timed, true, &when)?;

        // Al mismo tamaño, no la toca.
        let same = format!("de {start} a {start}");
        self.resize(timed.viewer.backend.as_mut(), start, &same)?;
        when = format!("{when}, un fotograma y un `resize` {same}, que no cambia el tamaño");
        let screen = self.timed_frame(&mut timed, true, &when)?;
        self.expect_same(
            &frozen,
            &screen,
            "lo que suman los fotogramas tiene que seguir siendo el último de antes de la \
             retención, porque un `resize` que no cambia el tamaño no la cierra",
            &when,
        )?;

        let new = self.grid(30, 8)?;
        let change = format!("de {start} a {new}");
        self.resize(timed.viewer.backend.as_mut(), new, &change)?;
        when = format!("{when}, un fotograma y un `resize` {change}");
        let update = self.full_after_resize(timed.viewer.backend.as_mut(), &when)?;
        self.expect_held(&update, false, &when)?;
        let screen = self.sum(&mut timed.viewer, update, &when)?.clone();
        let mut reference = self.backend(start)?;
        self.feed(reference.as_mut(), b"uno\r\ndos", &mut Vec::new())?;
        self.resize(reference.as_mut(), new, &change)?;
        let mut expected = self.snapshot(
            reference.as_mut(),
            SnapshotKind::Full,
            &format!(
                "{when}, en el backend nuevo que recibe «uno\\r\\ndos» en un solo `feed` y el \
                 mismo `resize`"
            ),
        )?;
        // Si el modo 2026 sigue puesto tras el cambio de tamaño lo decide
        // cada núcleo.
        expected.modes.sync_output = screen.modes.sync_output;
        expected.sync_held = false;
        self.expect_same(
            &expected,
            &screen,
            "el fotograma tiene que traer todo lo alimentado, porque el cambio de tamaño cierra \
             la retención",
            &when,
        )?;

        let again: &[u8] = b"\x1b[?2026h\r\ntres";
        self.timed_feed(&mut timed, again, &mut replies)?;
        when = format!(
            "{when}, el fotograma y un `feed` con {}, que abre otra retención",
            show(again)
        );
        let held = self.timed_frame(&mut timed, true, &when)?;
        let mut expected = screen;
        expected.sync_held = true;
        expected.modes.sync_output = true;
        self.expect_same(
            &expected,
            &held,
            "lo que suman los fotogramas tiene que ser el último de antes de la retención",
            &when,
        )
    }

    // --- `tick` ------------------------------------------------------------

    fn no_deadline_without_hold(&mut self, t0: Instant) -> Result<(), ContractViolation> {
        let mut backend = self.backend_of(20, 5)?;
        let mut when = "en un backend recién creado de 20x5".to_owned();
        self.expect_deadline(backend.as_ref(), t0, None, &when)?;
        self.tick(backend.as_mut(), t0, 0)?;
        when = format!("{when}, tras `tick(t0)`");
        self.expect_deadline(backend.as_ref(), t0, None, &when)?;
        self.feed(backend.as_mut(), b"hola", &mut Vec::new())?;
        when = format!("{when} y un `feed` con «hola»");
        self.expect_deadline(backend.as_ref(), t0, None, &when)?;
        let frame = self.snapshot(backend.as_mut(), SnapshotKind::SinceLast, &when)?;
        self.expect_held(&frame, false, &when)
    }

    fn hold_lifetime(&mut self, t0: Instant) -> Result<(), ContractViolation> {
        let size = self.grid(20, 5)?;
        let mut viewer = Viewer::new(self.backend(size)?);
        let mut replies = Vec::new();
        self.tick(viewer.backend.as_mut(), t0, 0)?;
        self.feed(viewer.backend.as_mut(), b"a", &mut replies)?;
        let mut when =
            "en un backend recién creado de 20x5, tras `tick(t0)`, un `feed` con «a»".to_owned();
        self.refresh(&mut viewer, SnapshotKind::SinceLast, &when)?;

        // Se abre: cuenta desde la última hora.
        self.tick(viewer.backend.as_mut(), t0, 40)?;
        let open: &[u8] = b"\x1b[?2026hb";
        self.feed(viewer.backend.as_mut(), open, &mut replies)?;
        when = format!(
            "{when}, un fotograma, `tick(t0 + 40ms)` y un `feed` con {}, que abre una retención",
            show(open)
        );
        self.expect_deadline(viewer.backend.as_ref(), t0, Some(190), &when)?;
        let frame = self.refresh(&mut viewer, SnapshotKind::SinceLast, &when)?;
        self.expect_held(frame, true, &when)?;

        // Antes del plazo no cambia nada.
        self.tick(viewer.backend.as_mut(), t0, 100)?;
        when = format!("{when}, un fotograma y `tick(t0 + 100ms)`");
        self.expect_deadline(viewer.backend.as_ref(), t0, Some(190), &when)?;
        self.feed(viewer.backend.as_mut(), b"c", &mut replies)?;
        when = format!("{when}, un `feed` con «c»");
        let frame = self.refresh(&mut viewer, SnapshotKind::SinceLast, &when)?;
        self.expect_held(frame, true, &when)?;
        self.tick(viewer.backend.as_mut(), t0, 189)?;
        when = format!("{when}, un fotograma y `tick(t0 + 189ms)`");
        self.expect_deadline(viewer.backend.as_ref(), t0, Some(190), &when)?;
        let frame = self.refresh(&mut viewer, SnapshotKind::SinceLast, &when)?;
        self.expect_held(frame, true, &when)?;

        // Con el plazo, vence, y sale todo.
        self.tick(viewer.backend.as_mut(), t0, 190)?;
        when = format!("{when}, un fotograma y `tick(t0 + 190ms)`, que llega al plazo");
        self.expect_deadline(viewer.backend.as_ref(), t0, None, &when)?;
        let update = self.snapshot(viewer.backend.as_mut(), SnapshotKind::SinceLast, &when)?;
        self.expect_held(&update, false, &when)?;
        let screen = self.sum(&mut viewer, update, &when)?.clone();
        let expected = self.reference(size, b"abc", true, false, &when)?;
        self.expect_same(
            &expected,
            &screen,
            "lo que suman los fotogramas tiene que traer todo lo alimentado, también lo que \
             llegó durante la retención, y el modo 2026 sigue puesto, porque vencer no cambia \
             nada para el programa",
            &when,
        )?;

        // Lo que llega después sin otro `ESC [ ? 2026 h` no se retiene.
        self.tick(viewer.backend.as_mut(), t0, 200)?;
        self.feed(viewer.backend.as_mut(), b"d", &mut replies)?;
        when = format!(
            "{when}, el fotograma, `tick(t0 + 200ms)` y un `feed` con «d», sin otro \
             `ESC [ ? 2026 h`"
        );
        self.expect_deadline(viewer.backend.as_ref(), t0, None, &when)?;
        let update = self.snapshot(viewer.backend.as_mut(), SnapshotKind::SinceLast, &when)?;
        self.expect_held(&update, false, &when)?;
        let screen = self.sum(&mut viewer, update, &when)?.clone();
        let expected = self.reference(size, b"abcd", true, false, &when)?;
        self.expect_same(
            &expected,
            &screen,
            "lo que suman los fotogramas tiene que traer todo lo alimentado",
            &when,
        )?;

        // El siguiente `ESC [ ? 2026 h` abre otra.
        self.tick(viewer.backend.as_mut(), t0, 300)?;
        let again: &[u8] = b"\x1b[?2026he";
        self.feed(viewer.backend.as_mut(), again, &mut replies)?;
        when = format!(
            "{when}, el fotograma, `tick(t0 + 300ms)` y un `feed` con {}, que abre otra \
             retención",
            show(again)
        );
        self.expect_deadline(viewer.backend.as_ref(), t0, Some(450), &when)?;
        let frame = self.refresh(&mut viewer, SnapshotKind::SinceLast, &when)?;
        self.expect_held(frame, true, &when)
    }

    fn earlier_tick_ignored(&mut self, t0: Instant) -> Result<(), ContractViolation> {
        let mut backend = self.backend_of(20, 5)?;
        self.tick(backend.as_mut(), t0, 500)?;
        self.tick(backend.as_mut(), t0, 300)?;
        let open: &[u8] = b"\x1b[?2026ha";
        self.feed(backend.as_mut(), open, &mut Vec::new())?;
        let mut when = format!(
            "en un backend recién creado de 20x5, tras `tick(t0 + 500ms)`, \
             `tick(t0 + 300ms)`, que es anterior, y un `feed` con {}, que abre una retención",
            show(open)
        );
        self.expect_deadline(backend.as_ref(), t0, Some(650), &when)?;
        self.tick(backend.as_mut(), t0, 600)?;
        self.tick(backend.as_mut(), t0, 550)?;
        when = format!("{when}, `tick(t0 + 600ms)` y `tick(t0 + 550ms)`, que es anterior");
        self.expect_deadline(backend.as_ref(), t0, Some(650), &when)?;
        let frame = self.snapshot(backend.as_mut(), SnapshotKind::SinceLast, &when)?;
        self.expect_held(&frame, true, &when)?;
        self.tick(backend.as_mut(), t0, 650)?;
        when = format!("{when}, un fotograma y `tick(t0 + 650ms)`");
        self.expect_deadline(backend.as_ref(), t0, None, &when)
    }

    fn reopen_does_not_extend(&mut self, t0: Instant) -> Result<(), ContractViolation> {
        let mut backend = self.backend_of(20, 5)?;
        let mut replies = Vec::new();
        self.tick(backend.as_mut(), t0, 0)?;
        self.feed(backend.as_mut(), b"\x1b[?2026ha", &mut replies)?;
        self.tick(backend.as_mut(), t0, 100)?;
        let again: &[u8] = b"\x1b[?2026hb";
        self.feed(backend.as_mut(), again, &mut replies)?;
        let when = format!(
            "en un backend recién creado de 20x5, tras `tick(t0)`, un `feed` con \
             «\\x1b[?2026ha», que abre una retención, `tick(t0 + 100ms)` y un `feed` con {}, \
             que la abre otra vez",
            show(again)
        );
        self.expect_deadline(backend.as_ref(), t0, Some(150), &when)
    }

    fn no_tick_no_hold(&mut self) -> Result<(), ContractViolation> {
        let size = self.grid(20, 5)?;
        let mut viewer = Viewer::new(self.backend(size)?);
        let mut replies = Vec::new();
        let open: &[u8] = b"\x1b[?2026hhola";
        self.feed(viewer.backend.as_mut(), open, &mut replies)?;
        let mut when = format!(
            "en un backend recién creado de 20x5, sin ningún `tick`, tras un `feed` con {}",
            show(open)
        );
        // Sin hora, el origen da igual: se pide `None`.
        let t0 = Instant::now();
        self.expect_deadline(viewer.backend.as_ref(), t0, None, &when)?;
        let update = self.snapshot(viewer.backend.as_mut(), SnapshotKind::SinceLast, &when)?;
        self.expect_held(&update, false, &when)?;
        self.sum(&mut viewer, update, &when)?;
        self.feed(viewer.backend.as_mut(), b" mundo", &mut replies)?;
        when = format!("{when}, un fotograma y un `feed` con « mundo»");
        let update = self.snapshot(viewer.backend.as_mut(), SnapshotKind::SinceLast, &when)?;
        self.expect_held(&update, false, &when)?;
        let screen = self.sum(&mut viewer, update, &when)?.clone();
        let expected = self.reference(size, b"hola mundo", true, false, &when)?;
        self.expect_same(
            &expected,
            &screen,
            "lo que suman los fotogramas tiene que traer todo lo alimentado, porque sin hora no \
             hay retención",
            &when,
        )
    }

    fn close_clears_deadline(&mut self, t0: Instant) -> Result<(), ContractViolation> {
        let start = self.grid(20, 5)?;
        let mut backend = self.backend(start)?;
        let mut replies = Vec::new();
        self.tick(backend.as_mut(), t0, 0)?;
        self.feed(backend.as_mut(), b"\x1b[?2026ha", &mut replies)?;
        self.tick(backend.as_mut(), t0, 50)?;
        let close: &[u8] = b"\x1b[?2026l";
        self.feed(backend.as_mut(), close, &mut replies)?;
        let mut when = format!(
            "en un backend recién creado de 20x5, tras `tick(t0)`, un `feed` con \
             «\\x1b[?2026ha», que abre una retención, `tick(t0 + 50ms)` y un `feed` con {}, \
             que la cierra",
            show(close)
        );
        self.expect_deadline(backend.as_ref(), t0, None, &when)?;

        // Abrir y cerrar en un mismo `feed` no deja plazo.
        self.tick(backend.as_mut(), t0, 60)?;
        let both: &[u8] = b"\x1b[?2026hb\x1b[?2026l";
        self.feed(backend.as_mut(), both, &mut replies)?;
        when = format!(
            "{when}, `tick(t0 + 60ms)` y un `feed` con {}, que abre una retención y la cierra \
             en el mismo `feed`",
            show(both)
        );
        self.expect_deadline(backend.as_ref(), t0, None, &when)?;

        // Un `resize` al mismo tamaño no la cierra; uno que cambia el tamaño,
        // sí.
        self.tick(backend.as_mut(), t0, 70)?;
        let open: &[u8] = b"\x1b[?2026hc";
        self.feed(backend.as_mut(), open, &mut replies)?;
        when = format!(
            "{when}, `tick(t0 + 70ms)` y un `feed` con {}, que abre otra",
            show(open)
        );
        self.expect_deadline(backend.as_ref(), t0, Some(220), &when)?;
        let same = format!("de {start} a {start}");
        self.resize(backend.as_mut(), start, &same)?;
        when = format!("{when}, y un `resize` {same}, que no cambia el tamaño");
        self.expect_deadline(backend.as_ref(), t0, Some(220), &when)?;
        let new = self.grid(30, 8)?;
        let change = format!("de {start} a {new}");
        self.resize(backend.as_mut(), new, &change)?;
        when = format!("{when}, y un `resize` {change}");
        self.expect_deadline(backend.as_ref(), t0, None, &when)
    }
}

/// Quien pinta un backend al que se le da la hora antes de cada `feed`, como
/// hace quien lo lleva: t0 más `ms` milisegundos, 5 más cada vez.
struct Timed {
    viewer: Viewer,
    t0: Instant,
    ms: u64,
}

impl Timed {
    fn new(backend: Box<dyn TerminalBackend>, t0: Instant) -> Self {
        Self {
            viewer: Viewer::new(backend),
            t0,
            ms: 0,
        }
    }
}

/// Una hora, contada desde t0, para enseñarla en un mensaje.
fn show_deadline(t0: Instant, at: Option<Instant>) -> String {
    match at {
        None => "`None`".to_owned(),
        Some(at) => match at.checked_duration_since(t0) {
            Some(after) => format!("t0 + {after:?}"),
            None => format!("t0 - {:?}", t0.saturating_duration_since(at)),
        },
    }
}

/// Quien pinta: un backend y la pantalla que lleva sumada, fotograma a
/// fotograma. `screen` es `None` hasta que se le pide el primero.
struct Viewer {
    backend: Box<dyn TerminalBackend>,
    screen: Option<Frame>,
}

impl Viewer {
    fn new(backend: Box<dyn TerminalBackend>) -> Self {
        Self {
            backend,
            screen: None,
        }
    }
}

/// Un paso de una [`Sequence`].
#[derive(Debug, Clone, Copy)]
enum Step {
    /// Un `feed` con estos bytes.
    Feed(&'static [u8]),
    /// Un `resize` a estas columnas y filas.
    Resize(u16, u16),
    /// Un `snapshot(SinceLast)`, que se suma a lo que lleva quien pinta.
    Frame,
}

/// Una secuencia: unos pasos, con `resize` entre los `feed` y los
/// fotogramas, para un backend de un tamaño.
struct Sequence {
    name: &'static str,
    cols: u16,
    rows: u16,
    steps: &'static [Step],
}

/// Las secuencias que comprueba [`snapshot_reflects_everything_fed`]: en
/// todas, tras un `resize` llega un `feed` antes del fotograma, o hay dos
/// `resize` seguidos, o uno que no cambia el tamaño.
const SEQUENCES: [Sequence; 4] = [
    Sequence {
        name: "agrandar y escribir antes del fotograma",
        cols: 20,
        rows: 5,
        steps: &[
            Step::Feed(b"hola"),
            Step::Frame,
            Step::Resize(30, 8),
            Step::Feed(b"x\x1b[7;1Hnueva"),
            Step::Frame,
            Step::Feed(b"\x1b[1;1Hy"),
            Step::Frame,
        ],
    },
    Sequence {
        name: "encoger y escribir antes del fotograma",
        cols: 20,
        rows: 5,
        steps: &[
            Step::Feed(b"uno\r\ndos\r\ntres"),
            Step::Frame,
            Step::Resize(10, 3),
            Step::Feed(b"\r\ncuatro"),
            Step::Frame,
        ],
    },
    Sequence {
        name: "dos `resize` que vuelven al tamaño de antes",
        cols: 20,
        rows: 5,
        steps: &[
            Step::Feed(b"\x1b[5;1Hhola"),
            Step::Frame,
            Step::Resize(20, 3),
            Step::Resize(20, 5),
            Step::Frame,
            Step::Feed(b"\x1b[1;1Hz"),
            Step::Frame,
        ],
    },
    Sequence {
        name: "un `resize` al mismo tamaño entre un `feed` y su fotograma",
        cols: 20,
        rows: 5,
        steps: &[
            Step::Frame,
            Step::Feed(b"abc"),
            Step::Resize(20, 5),
            Step::Frame,
        ],
    },
];

/// Junta las partes de una enumeración: «a», «a y b», «a, b y c».
fn listed(parts: &[String]) -> String {
    match parts.split_last() {
        None => String::new(),
        Some((last, [])) => last.clone(),
        Some((last, rest)) => format!("{} y {last}", rest.join(", ")),
    }
}

/// `true` si `reply` tiene la forma de la respuesta a `CSI c`: `CSI ? … c`,
/// con números separados por `;` en medio, y al menos uno.
fn is_device_attributes(reply: &[u8]) -> bool {
    let params = reply
        .strip_prefix(b"\x1b[?")
        .and_then(|rest| rest.strip_suffix(b"c"));
    params.is_some_and(|params| {
        params.iter().any(u8::is_ascii_digit)
            && params
                .iter()
                .all(|byte| byte.is_ascii_digit() || *byte == b';')
    })
}

/// Unos bytes, para enseñarlos en un mensaje.
fn show(bytes: &[u8]) -> String {
    if bytes.is_empty() {
        "nada".to_owned()
    } else {
        format!("«{}»", bytes.escape_ascii())
    }
}

/// En qué se diferencian dos fotogramas para quien los pinta, o `None` si en
/// nada. No compara [`Frame::full`], ni el orden de las tablas de cada fila.
fn difference(expected: &Frame, got: &Frame) -> Option<String> {
    if expected.size != got.size {
        return Some(format!(
            "El tamaño: se esperaba {} y hay {}.",
            expected.size, got.size
        ));
    }
    if expected.rows.len() != got.rows.len() {
        return Some(format!(
            "Las filas: se esperaban {} y hay {}.",
            expected.rows.len(),
            got.rows.len()
        ));
    }
    for (expected, got) in expected.rows.iter().zip(&got.rows) {
        if let Some(difference) = row_difference(expected, got) {
            return Some(difference);
        }
    }
    if expected.cursor != got.cursor {
        return Some(format!(
            "El cursor: se esperaba {:?} y hay {:?}.",
            expected.cursor, got.cursor
        ));
    }
    if expected.modes != got.modes {
        return Some(format!(
            "Los modos: se esperaba {:?} y hay {:?}.",
            expected.modes, got.modes
        ));
    }
    if expected.sync_held != got.sync_held {
        return Some(format!(
            "La retención de salida sincronizada: se esperaba {} y hay {}.",
            expected.sync_held, got.sync_held
        ));
    }
    if expected.title != got.title {
        return Some(format!(
            "El título: se esperaba {:?} y hay {:?}.",
            expected.title, got.title
        ));
    }
    if expected.top_line != got.top_line || expected.lines != got.lines {
        return Some(format!(
            "Las líneas: se esperaba que la fila 0 fuera la línea {} y que se conservaran de la \
             {} a la {}, y el fotograma dice que su fila 0 es la línea {} y que se conservan de \
             la {} a la {}.",
            expected.top_line,
            expected.lines.first,
            expected.lines.last,
            got.top_line,
            got.lines.first,
            got.lines.last
        ));
    }
    None
}

/// En qué se diferencian dos filas, o `None` si en nada.
fn row_difference(expected: &FrameRow, got: &FrameRow) -> Option<String> {
    if expected.y != got.y {
        return Some(format!(
            "Las filas: se esperaba la fila {} y en su puesto hay la {}.",
            expected.y, got.y
        ));
    }
    let y = expected.y;
    let (expected_text, got_text) = (expected.text(), got.text());
    if expected_text != got_text {
        // Sin los espacios del final, salvo que la diferencia esté ahí.
        let (wanted, found) = match (expected_text.trim_end(), got_text.trim_end()) {
            (wanted, found) if wanted == found => (expected_text.as_str(), got_text.as_str()),
            trimmed => trimmed,
        };
        return Some(format!(
            "La fila {y}: se esperaba {wanted:?} y hay {found:?}."
        ));
    }
    if expected.wrapped != got.wrapped {
        return Some(format!(
            "La fila {y}: se esperaba `wrapped` = {} y hay {}.",
            expected.wrapped, got.wrapped
        ));
    }
    if expected.cells.len() != got.cells.len() {
        return Some(format!(
            "La fila {y}: se esperaban {} celdas y hay {}.",
            expected.cells.len(),
            got.cells.len()
        ));
    }
    for (x, (wanted, found)) in expected.cells.iter().zip(&got.cells).enumerate() {
        let same = wanted.ch == found.ch
            && wanted.width == found.width
            && wanted.fg == found.fg
            && wanted.bg == found.bg
            && wanted.attrs == found.attrs
            && wanted.underline == found.underline
            && wanted.underline_color == found.underline_color
            && expected.grapheme_of(wanted) == got.grapheme_of(found)
            && expected.link_of(wanted) == got.link_of(found);
        if !same {
            return Some(format!(
                "La celda de la fila {y}, columna {x}: se esperaba {wanted:?}, con el grafema \
                 {:?} y el enlace {:?}, y hay {found:?}, con el grafema {:?} y el enlace {:?}.",
                expected.grapheme_of(wanted),
                expected.link_of(wanted),
                got.grapheme_of(found),
                got.link_of(found)
            ));
        }
    }
    None
}

/// Un guion: unos bytes, partidos en trozos, para un backend de un tamaño.
struct Script {
    name: String,
    cols: u16,
    rows: u16,
    chunks: Vec<Vec<u8>>,
}

impl Script {
    fn new(name: &str, cols: u16, rows: u16, chunks: &[&[u8]]) -> Self {
        Self {
            name: name.to_owned(),
            cols,
            rows,
            chunks: chunks.iter().map(|chunk| chunk.to_vec()).collect(),
        }
    }
}

/// Los cinco textos del «fotograma atrasado» de la nota 0004: un carácter y,
/// en otro `feed`, el que se pega a él.
const LATE_FRAME_TEXTS: [(&str, &str, &str); 5] = [
    ("U+200B detrás de «a»", "a", "\u{200b}"),
    ("U+200D detrás de «a»", "a", "\u{200d}"),
    ("U+0301 detrás de «e»", "e", "\u{301}"),
    ("U+FE0F detrás de U+2764", "\u{2764}", "\u{fe0f}"),
    ("U+0E35 detrás de U+0E17", "\u{e17}", "\u{e35}"),
];

/// Los guiones que comprueba [`snapshot_reflects_everything_fed`].
fn built_in_scripts() -> Vec<Script> {
    let mut scripts = vec![
        Script::new("texto en trozos", 20, 5, &[b"ho", b"la", b"\r\n", b"mundo"]),
        Script::new(
            "sobrescribir y borrar",
            20,
            5,
            &[
                b"abcdef\r\nsegunda",
                b"\rxy",
                b"\x1b[K",
                b"\x1b[1;3Hz",
                b"\x1b[2;1H\x1b[2K",
                b"\x1b[2J",
            ],
        ),
        Script::new(
            "desplazamiento",
            10,
            4,
            &[
                b"1\r\n2\r\n",
                b"3\r\n4\r\n5",
                b"\r\n6\r\n7\r\n8\r\n9",
                b"\r\n",
            ],
        ),
        Script::new(
            "ajuste automático",
            10,
            4,
            &[b"0123456789", b"ab", b"cdefghijklmnopqrstuvwxyz0123456789"],
        ),
        Script::new(
            "secuencia de escape cortada entre dos `feed`",
            20,
            5,
            &[b"ab\x1b", b"[", b"3", b";5", b"Hc", b"\x1b[", b"1;1Hd"],
        ),
        // Los de cuatro bytes, cortados por los tres sitios posibles.
        Script::new(
            "carácter UTF-8 cortado entre dos `feed`",
            20,
            5,
            &[
                b"a\xc3",
                b"\xb1o \xe4",
                b"\xb8",
                b"\x96b",
                b"\xf0\x9f",
                b"\x98\x80c",
                b"\xf0",
                b"\x9f\x98\x81d",
                b"\xf0\x9f\x98",
                b"\x82e",
            ],
        ),
        Script::new(
            "carácter ancho al final de la fila",
            10,
            4,
            &[
                b"012345678",
                "世".as_bytes(),
                "界x".as_bytes(),
                b"\r\xc3\xb1",
            ],
        ),
        // El último trozo solo cambia el título: ninguna fila.
        Script::new(
            "título",
            20,
            5,
            &[
                b"\x1b]2;uno",
                b" dos\x07x",
                b"\x1b]0;tres\x1b",
                b"\\y",
                b"\x1b]2;cuatro\x07",
            ],
        ),
        Script::new(
            "modos",
            20,
            5,
            &[
                b"\x1b[?2004h",
                b"\x1b[?1004h\x1b[?1h",
                b"\x1b[?1000h\x1b[?25l",
                b"principal\x1b[?1049h",
                b"\x1b[Halternativa",
                b"\x1b[?1049l",
                b"\x1b[?2004l\x1b[?1004l\x1b[?1l\x1b[?1000l\x1b[?25h",
            ],
        ),
        Script::new(
            "estilos",
            20,
            5,
            &[
                b"\x1b[1mA",
                b"\x1b[31mB",
                b"\x1b[0mC",
                b"\x1b[4mD\x1b[m",
                b"\rE",
            ],
        ),
        // El texto no cambia: solo cómo se pinta.
        Script::new(
            "solo cambia el estilo",
            20,
            5,
            &[b"A", b"\r\x1b[1;31mA", b"\r\x1b[mA"],
        ),
        // La respuesta sale por `replies`; aquí solo cuenta que contestar
        // no se lleve las filas cambiadas.
        Script::new(
            "una consulta en mitad del texto",
            20,
            5,
            &[b"uno", b"\r\ndos\x1b[6n", b"\r\ntres"],
        ),
    ];
    for (mode, prefix) in [
        ("con el modo 2027 como arranca", &b""[..]),
        ("con el modo 2027 apagado", &b"\x1b[?2027l"[..]),
        ("con el modo 2027 encendido", &b"\x1b[?2027h"[..]),
    ] {
        for (text, base, mark) in LATE_FRAME_TEXTS {
            let mut first = prefix.to_vec();
            first.extend_from_slice(base.as_bytes());
            scripts.push(Script {
                name: format!("{text}, en otro `feed`, {mode}"),
                cols: 20,
                rows: 5,
                chunks: vec![first, mark.as_bytes().to_vec(), b"b".to_vec()],
            });
        }
    }
    // Mirar el modo al pedir el fotograma no basta: puede haberse apagado y
    // encendido dentro del mismo `feed` (nota 0004, «Decisiones
    // (2026-12-17)», punto 2).
    for (text, base, mark) in LATE_FRAME_TEXTS {
        let mut first = b"\x1b[?2027h".to_vec();
        first.extend_from_slice(base.as_bytes());
        let mut second = b"\x1b[?2027l".to_vec();
        second.extend_from_slice(mark.as_bytes());
        second.extend_from_slice(b"\x1b[?2027h");
        scripts.push(Script {
            name: format!(
                "{text}, en otro `feed` que apaga el modo 2027 antes y lo enciende después"
            ),
            cols: 20,
            rows: 5,
            chunks: vec![first, second, b"b".to_vec()],
        });
    }
    // Refrescar solo la fila del cursor tampoco: el mismo `feed` puede
    // bajarlo de fila.
    for (text, base, mark) in LATE_FRAME_TEXTS {
        let mut first = b"\x1b[?2027l".to_vec();
        first.extend_from_slice(base.as_bytes());
        let mut second = mark.as_bytes().to_vec();
        second.extend_from_slice(b"\r\n");
        scripts.push(Script {
            name: format!(
                "{text}, en otro `feed` que sigue con un salto de línea, con el modo 2027 apagado"
            ),
            cols: 20,
            rows: 5,
            chunks: vec![first, second, b"b".to_vec()],
        });
    }
    scripts
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::toy::{Flaw, ToyBackend};
    use crate::{Cell, CellWidth, Error};

    /// Una función que crea backends de juguete, con un fallo o sin él.
    fn toy(flaw: Option<Flaw>) -> impl FnMut(GridSize) -> crate::Result<Box<dyn TerminalBackend>> {
        move |size| {
            Ok(match flaw {
                Some(flaw) => Box::new(ToyBackend::with_flaw(size, flaw)),
                None => Box::new(ToyBackend::new(size)),
            })
        }
    }

    /// El mensaje con el que falla la regla de las respuestas.
    fn replies_failure(flaw: Flaw) -> String {
        let violation = replies_from_first_byte(toy(Some(flaw))).unwrap_err();
        assert_eq!(violation.rule(), REPLIES_RULE);
        violation.to_string()
    }

    /// El mensaje con el que falla la regla del fotograma.
    fn snapshot_failure(flaw: Flaw) -> String {
        let violation = snapshot_reflects_everything_fed(toy(Some(flaw))).unwrap_err();
        assert_eq!(violation.rule(), SNAPSHOT_RULE);
        violation.to_string()
    }

    fn assert_mentions(message: &str, parts: &[&str]) {
        for part in parts {
            assert!(message.contains(part), "falta «{part}» en: {message}");
        }
    }

    #[test]
    fn el_backend_correcto_cumple_las_seis_reglas() {
        let mut created = 0;
        replies_from_first_byte(|size| {
            created += 1;
            Ok(Box::new(ToyBackend::new(size)))
        })
        .unwrap();
        assert_eq!(created, 12, "un backend nuevo por caso");

        let mut created = 0;
        snapshot_reflects_everything_fed(|size| {
            created += 1;
            Ok(Box::new(ToyBackend::new(size)))
        })
        .unwrap();
        assert!(created > 100, "se crearon {created}");

        let mut created = 0;
        sync_hold_delivers_no_new_rows(|size| {
            created += 1;
            Ok(Box::new(ToyBackend::new(size)))
        })
        .unwrap();
        assert_eq!(created, 15, "un backend por caso, y los de referencia");

        let mut created = 0;
        tick_expires_sync_hold(|size| {
            created += 1;
            Ok(Box::new(ToyBackend::new(size)))
        })
        .unwrap();
        assert_eq!(created, 9, "un backend por caso, y los de referencia");

        let mut created = 0;
        color_queries_use_default_colors(|size| {
            created += 1;
            Ok(Box::new(ToyBackend::new(size)))
        })
        .unwrap();
        assert_eq!(created, 26, "un backend por caso");

        let mut created = 0;
        scroll_moves_only_what_is_seen(|size| {
            created += 1;
            Ok(Box::new(ToyBackend::new(size)))
        })
        .unwrap();
        assert_eq!(created, 62, "un backend por caso, y los de referencia");

        let mut created = 0;
        text_between_cells_is_what_is_written(|size| {
            created += 1;
            Ok(Box::new(ToyBackend::new(size)))
        })
        .unwrap();
        assert_eq!(created, 13, "un backend por caso, y los de referencia");
    }

    /// Las siete reglas a la vez, con un backend que se crea como se le
    /// pide.
    fn all_rules<F>(mut new_backend: F)
    where
        F: FnMut(GridSize) -> crate::Result<Box<dyn TerminalBackend>>,
    {
        replies_from_first_byte(&mut new_backend).unwrap();
        snapshot_reflects_everything_fed(&mut new_backend).unwrap();
        sync_hold_delivers_no_new_rows(&mut new_backend).unwrap();
        tick_expires_sync_hold(&mut new_backend).unwrap();
        color_queries_use_default_colors(&mut new_backend).unwrap();
        scroll_moves_only_what_is_seen(&mut new_backend).unwrap();
        text_between_cells_is_what_is_written(&mut new_backend).unwrap();
    }

    /// La cuenta de las líneas no depende de lo que conserve el historial:
    /// el juguete correcto pasa las siete reglas sin historial, con una
    /// línea y con dos, y entonces el historial rota dentro de las
    /// comprobaciones.
    #[test]
    fn el_backend_correcto_con_un_historial_corto_cumple_las_siete_reglas() {
        for lines in [0, 1, crate::toy::SHORT_HISTORY] {
            all_rules(|size| -> crate::Result<Box<dyn TerminalBackend>> {
                Ok(Box::new(ToyBackend::with_history(size, lines)))
            });
        }
    }

    /// La regla de entrada no cambia nada de lo que comprueba el contrato:
    /// el juguete pasa las siete reglas con cualquier configuración.
    #[test]
    fn el_backend_correcto_cumple_las_siete_reglas_con_cualquier_regla_de_entrada() {
        for kitty_keyboard in [false, true] {
            for win32_input in [false, true] {
                let input = crate::InputConfig {
                    kitty_keyboard,
                    win32_input,
                };
                all_rules(|size| -> crate::Result<Box<dyn TerminalBackend>> {
                    Ok(Box::new(ToyBackend::with_input_config(size, input)))
                });
            }
        }
    }

    /// Lo que el backend escriba en el `feed` que enciende el modo 2048 no se
    /// mira (nota 0004, «Decisiones (2026-12-19), paquete P7», punto 13): uno
    /// que, como libghostty, contesta en ese momento con el aviso de tamaño
    /// cumple las siete reglas.
    #[test]
    fn el_backend_que_avisa_del_tamano_al_encender_el_modo_2048_cumple_las_siete_reglas() {
        let cell_px = CellPixels::new(8, 16).unwrap();
        all_rules(|size| -> crate::Result<Box<dyn TerminalBackend>> {
            Ok(Box::new(ToyBackend::with_size_report_on_enable(
                size, cell_px,
            )))
        });

        // Y contesta de verdad: si no, este test no probaría nada.
        let size = GridSize::new(80, 24).unwrap();
        let mut backend = ToyBackend::with_size_report_on_enable(size, cell_px);
        let mut replies = Vec::new();
        backend.feed(b"\x1b[?2048h", &mut replies).unwrap();
        assert_eq!(replies, crate::in_band_size_report(size, cell_px));
    }

    /// Renumerar las líneas cuando el historial suelta la más antigua solo
    /// se ve si el historial rota dentro de la comprobación: con uno largo,
    /// el backend con ese fallo pasa las cinco primeras reglas, y la sexta solo
    /// lo ve al borrar el historial. Por eso cada backend las llama también con
    /// un historial corto.
    #[test]
    fn renumerar_al_rotar_el_historial_solo_se_ve_con_un_historial_corto() {
        let message = snapshot_failure(Flaw::HistoryRenumbers);
        assert_mentions(
            &message,
            &[
                "tras un `feed` con ocho líneas",
                "su fila 0 es la línea 2 y que la última es la 6",
            ],
        );
        let long = |size| -> crate::Result<Box<dyn TerminalBackend>> {
            Ok(Box::new(ToyBackend::with_flaw_and_history(
                size,
                Flaw::HistoryRenumbers,
                1000,
            )))
        };
        replies_from_first_byte(long).unwrap();
        snapshot_reflects_everything_fed(long).unwrap();
        sync_hold_delivers_no_new_rows(long).unwrap();
        tick_expires_sync_hold(long).unwrap();
        color_queries_use_default_colors(long).unwrap();
        let violation = scroll_moves_only_what_is_seen(long).unwrap_err();
        assert_mentions(violation.detail(), &["`ESC [ 3 J` y dos líneas más"]);
    }

    #[test]
    fn los_guiones_incluyen_los_cinco_textos_del_fotograma_atrasado_en_los_tres_modos() {
        let scripts = built_in_scripts();
        assert_eq!(scripts.len(), 37);
        let late: Vec<&Script> = scripts
            .iter()
            .filter(|script| script.name.contains("en otro `feed`, con el modo 2027"))
            .collect();
        assert_eq!(late.len(), 15);
        for script in &late {
            assert_eq!(script.chunks.len(), 3, "{}", script.name);
            assert_eq!(script.chunks[2], b"b", "{}", script.name);
        }
        for (_, base, mark) in LATE_FRAME_TEXTS {
            let with_text = late
                .iter()
                .filter(|script| {
                    script.chunks[0].ends_with(base.as_bytes())
                        && script.chunks[1] == mark.as_bytes()
                })
                .count();
            assert_eq!(with_text, 3, "{base:?} y {mark:?}");
        }
        assert_eq!(
            late.iter()
                .filter(|script| script.chunks[0].starts_with(b"\x1b[?2027l"))
                .count(),
            5
        );
        assert_eq!(
            late.iter()
                .filter(|script| script.chunks[0].starts_with(b"\x1b[?2027h"))
                .count(),
            5
        );

        // Los cinco textos, con el modo apagado y encendido otra vez dentro
        // del `feed` del carácter, y con el carácter seguido de un salto de
        // línea en su `feed`.
        let toggled: Vec<&Script> = scripts
            .iter()
            .filter(|script| script.name.contains("que apaga el modo 2027 antes"))
            .collect();
        let newline: Vec<&Script> = scripts
            .iter()
            .filter(|script| script.name.contains("que sigue con un salto de línea"))
            .collect();
        assert_eq!((toggled.len(), newline.len()), (5, 5));
        for ((_, base, mark), (toggled, newline)) in
            LATE_FRAME_TEXTS.iter().zip(toggled.iter().zip(&newline))
        {
            let on_then_base = [&b"\x1b[?2027h"[..], base.as_bytes()].concat();
            let off_mark_on = [&b"\x1b[?2027l"[..], mark.as_bytes(), b"\x1b[?2027h"].concat();
            assert_eq!(
                toggled.chunks,
                [on_then_base, off_mark_on, b"b".to_vec()],
                "{}",
                toggled.name
            );
            let off_then_base = [&b"\x1b[?2027l"[..], base.as_bytes()].concat();
            let mark_newline = [mark.as_bytes(), b"\r\n"].concat();
            assert_eq!(
                newline.chunks,
                [off_then_base, mark_newline, b"b".to_vec()],
                "{}",
                newline.name
            );
        }
        // Ninguno abre una retención de salida sincronizada.
        for script in &scripts {
            let bytes = script.chunks.concat();
            assert!(
                !bytes.windows(4).any(|window| window == b"2026"),
                "{}",
                script.name
            );
        }
    }

    // --- Fallos de la regla de las respuestas ------------------------------

    #[test]
    fn una_respuesta_tardia_incumple_la_regla_de_las_respuestas() {
        let message = replies_failure(Flaw::LateReply);
        assert_mentions(
            &message,
            &[
                "contrato de `TerminalBackend` incumplido",
                "«las respuestas salen en `replies` desde el primer byte»",
                "el primer `feed` de un backend recién creado",
                r"Se esperaba en `replies` «\x1b[1;1R» y hay nada",
            ],
        );
        // El fotograma no tiene nada que ver: la otra regla se cumple.
        snapshot_reflects_everything_fed(toy(Some(Flaw::LateReply))).unwrap();
    }

    #[test]
    fn no_contestar_a_los_atributos_del_dispositivo_la_incumple() {
        let message = replies_failure(Flaw::NoDeviceAttributes);
        assert_mentions(
            &message,
            &["`ESC [ c`", "de la forma `ESC [ ? … c` y hay nada"],
        );
    }

    #[test]
    fn olvidar_media_consulta_entre_dos_feed_la_incumple() {
        let message = replies_failure(Flaw::ForgetsSplitSequences);
        assert_mentions(
            &message,
            &[
                "un byte por `feed`",
                "con su último byte tiene que salir la respuesta",
                r"Se esperaba en `replies` «\x1b[1;3R» y hay nada",
            ],
        );
    }

    #[test]
    fn vaciar_replies_la_incumple() {
        let message = replies_failure(Flaw::ClearsReplies);
        assert_mentions(
            &message,
            &[
                "ya llevaba «antes»",
                r"Se esperaba en `replies` «antes\x1b[1;1R» y hay «\x1b[1;1R»",
            ],
        );
    }

    #[test]
    fn repetir_una_respuesta_mas_tarde_la_incumple() {
        let message = replies_failure(Flaw::RepeatsReply);
        assert_mentions(
            &message,
            &[
                "ya se había contestado en su `feed`",
                r"`replies` recibió «\x1b[1;1R»",
                "Una respuesta sale una sola vez",
            ],
        );
    }

    #[test]
    fn contestar_con_el_cursor_del_ultimo_fotograma_la_incumple() {
        let message = replies_failure(Flaw::ReplyUsesFrameCursor);
        assert_mentions(
            &message,
            &[
                "se dio un `feed` con «ab», se pidió un fotograma y se dio otro `feed` con «cd»",
                "con la posición del cursor en el momento de la consulta, no la del fotograma",
                r"Se esperaba en `replies` «\x1b[1;5R» y hay «\x1b[1;3R»",
            ],
        );
        // Mientras no se pide ningún fotograma, ese backend contesta bien.
        let mut backend =
            ToyBackend::with_flaw(GridSize::new(80, 24).unwrap(), Flaw::ReplyUsesFrameCursor);
        let mut replies = Vec::new();
        backend.feed(b"ab\x1b[6n", &mut replies).unwrap();
        assert_eq!(replies, b"\x1b[1;3R");
    }

    #[test]
    fn retrasar_las_respuestas_desde_el_primer_fotograma_la_incumple() {
        let message = replies_failure(Flaw::LateReplyAfterSnapshot);
        assert_mentions(
            &message,
            &[
                "se pidió un fotograma y se dio otro `feed`",
                "la respuesta sale en ese mismo `feed`",
                r"Se esperaba en `replies` «\x1b[1;5R» y hay nada",
            ],
        );
    }

    #[test]
    fn el_aviso_de_tamano_no_sale_por_replies() {
        let message = replies_failure(Flaw::LateSizeReport);
        assert_mentions(
            &message,
            &[
                "se pidieron los avisos de tamaño con `ESC [ ? 2048 h`",
                "sale la respuesta a esa consulta y nada más",
                r"hay «\x1b[48;30;100;480;800t\x1b[2;3R»",
            ],
        );
        // Sin el modo 2048, ese backend no guarda ningún aviso.
        let mut backend =
            ToyBackend::with_flaw(GridSize::new(80, 24).unwrap(), Flaw::LateSizeReport);
        let cell = CellPixels::new(8, 16).unwrap();
        backend
            .resize(GridSize::new(100, 30).unwrap(), cell)
            .unwrap();
        let mut replies = Vec::new();
        backend.feed(b"x", &mut replies).unwrap();
        assert_eq!(replies, b"");
    }

    #[test]
    fn la_forma_de_los_atributos_del_dispositivo() {
        for reply in [&b"\x1b[?62;22c"[..], b"\x1b[?1;2c", b"\x1b[?6c"] {
            assert!(is_device_attributes(reply), "{}", show(reply));
        }
        for reply in [
            &b""[..],
            b"\x1b[?c",
            b"\x1b[?;c",
            b"\x1b[?62;22",
            b"\x1b[62;22c",
            b"?62;22c",
            b"62;22c",
            b"\x1b[?62;22c\x1b[1;1R",
            b"\x1b[1;1R\x1b[?62;22c",
            b"\x1b[?62 22c",
            b"\x1b[?62;22cc",
            b"c",
            b"\x1b[?",
        ] {
            assert!(!is_device_attributes(reply), "{}", show(reply));
        }
    }

    // --- Todos los fallos del juguete --------------------------------------

    /// Lo que le pasa a un fallo del juguete con cada regla: `None` si la
    /// cumple, o trozos del mensaje con el que la incumple.
    struct Case {
        flaw: Flaw,
        replies: Option<&'static [&'static str]>,
        snapshot: Option<&'static [&'static str]>,
        sync: Option<&'static [&'static str]>,
        tick: Option<&'static [&'static str]>,
        colors: Option<&'static [&'static str]>,
        scroll: Option<&'static [&'static str]>,
        text: Option<&'static [&'static str]>,
    }

    impl Case {
        /// Un fallo que no incumple ninguna regla, para empezar.
        fn new(flaw: Flaw) -> Self {
            Self {
                flaw,
                replies: None,
                snapshot: None,
                sync: None,
                tick: None,
                colors: None,
                scroll: None,
                text: None,
            }
        }

        /// Además, incumple la regla de la retención.
        fn and_sync(mut self, parts: &'static [&'static str]) -> Self {
            self.sync = Some(parts);
            self
        }

        /// Además, incumple la regla de `tick`.
        fn and_tick(mut self, parts: &'static [&'static str]) -> Self {
            self.tick = Some(parts);
            self
        }

        /// Además, incumple la regla de las consultas de color.
        fn and_colors(mut self, parts: &'static [&'static str]) -> Self {
            self.colors = Some(parts);
            self
        }

        /// Además, incumple la regla de moverse por el historial.
        fn and_scroll(mut self, parts: &'static [&'static str]) -> Self {
            self.scroll = Some(parts);
            self
        }

        /// Además, incumple la regla del texto entre dos celdas.
        fn and_text(mut self, parts: &'static [&'static str]) -> Self {
            self.text = Some(parts);
            self
        }
    }

    /// Un fallo que incumple la regla de las respuestas.
    fn fails_replies(flaw: Flaw, parts: &'static [&'static str]) -> Case {
        Case {
            replies: Some(parts),
            ..Case::new(flaw)
        }
    }

    /// Un fallo que incumple la regla del fotograma.
    fn fails_snapshot(flaw: Flaw, parts: &'static [&'static str]) -> Case {
        Case {
            snapshot: Some(parts),
            ..Case::new(flaw)
        }
    }

    /// Un fallo que incumple la regla de la retención.
    fn fails_sync(flaw: Flaw, parts: &'static [&'static str]) -> Case {
        Case::new(flaw).and_sync(parts)
    }

    /// Un fallo que incumple la regla de `tick`.
    fn fails_tick(flaw: Flaw, parts: &'static [&'static str]) -> Case {
        Case::new(flaw).and_tick(parts)
    }

    /// Un fallo que incumple la regla de las consultas de color.
    fn fails_colors(flaw: Flaw, parts: &'static [&'static str]) -> Case {
        Case::new(flaw).and_colors(parts)
    }

    /// Un fallo que incumple la regla de moverse por el historial.
    fn fails_scroll(flaw: Flaw, parts: &'static [&'static str]) -> Case {
        Case::new(flaw).and_scroll(parts)
    }

    /// Un fallo que incumple la regla del texto entre dos celdas.
    fn fails_text(flaw: Flaw, parts: &'static [&'static str]) -> Case {
        Case::new(flaw).and_text(parts)
    }

    /// Todos los fallos del juguete, en el orden de [`Flaw::ALL`], con la
    /// comprobación en la que cae cada uno.
    fn cases() -> Vec<Case> {
        vec![
            fails_replies(
                Flaw::LateReply,
                &[
                    "el primer `feed` de un backend recién creado llevaba solo `ESC [ 6 n`",
                    r"Se esperaba en `replies` «\x1b[1;1R» y hay nada",
                ],
            ).and_sync(&[r"aunque la retención siga abierta. Se esperaba en `replies` «\x1b[1;3R» y hay nada"])
            .and_colors(&[
                "la consulta del color del texto",
                r"Se esperaba en `replies` «\x1b]10;rgb:a1a1/a2a2/a3a3\x07» y hay nada",
            ]).and_scroll(&["`scroll(By(-3))`", r"Se esperaba en `replies` «\x1b[5;4R» y hay nada"]),
            fails_replies(
                Flaw::DuplicatesReply,
                &[r"Se esperaba en `replies` «\x1b[1;1R» y hay «\x1b[1;1R\x1b[1;1R»"],
            ).and_sync(&[r"Se esperaba en `replies` «\x1b[1;3R» y hay «\x1b[1;3R\x1b[1;3R»"])
            .and_colors(&[
                "tiene que contestarlas en el orden en que llegaron",
                r"y hay «\x1b[1;1R\x1b[1;1R\x1b]11;",
            ]).and_scroll(&["`scroll(By(-3))`", r"Se esperaba en `replies` «\x1b[5;4R» y hay «\x1b[5;4R\x1b[5;4R»"]),
            fails_replies(
                Flaw::NoDeviceAttributes,
                &["de la forma `ESC [ ? … c` y hay nada"],
            )
            .and_colors(&[
                "tiene que contestarlas en el orden en que llegaron",
                r"y hay «\x1b[1;1R\x1b]11;rgb:b1b1/b2b2/b3b3\x07\x1b]4;1;",
            ]),
            fails_replies(
                Flaw::MalformedDeviceAttributes,
                &[r"de la forma `ESC [ ? … c` y hay «\x1b[?62;22»"],
            )
            .and_colors(&[
                "tiene que contestarlas en el orden en que llegaron",
                r"y hay «\x1b[1;1R\x1b]11;rgb:b1b1/b2b2/b3b3\x07\x1b[?62;22\x1b]4;1;",
            ]),
            Case {
                flaw: Flaw::ForgetsSplitSequences,
                replies: Some(&[
                    "un byte por `feed`",
                    r"Se esperaba en `replies` «\x1b[1;3R» y hay nada",
                ]),
                snapshot: Some(&[
                    "guion «secuencia de escape cortada entre dos `feed`»",
                    "tras el trozo 2 de 7, que es «[»",
                ]),
                colors: Some(&[
                    r"la consulta del color del fondo llegaba partida en dos `feed`, uno con «\x1b» y otro con «]11;?\x07», y con el segundo tiene que salir la respuesta",
                    r"Se esperaba en `replies` «\x1b]11;rgb:b1b1/b2b2/b3b3\x07» y hay nada",
                ]),
                ..Case::new(Flaw::ForgetsSplitSequences)
            },
            fails_replies(
                Flaw::RepliesAtEndOfFeed,
                &[
                    "cada una con la posición del cursor en el momento de su consulta",
                    r"Se esperaba en `replies` «\x1b[1;3R\x1b[1;5R» y hay «\x1b[1;5R\x1b[1;5R»",
                ],
            )
            .and_colors(&[
                "tiene que contestarlas en el orden en que llegaron",
                r"y hay «\x1b]11;rgb:b1b1/b2b2/b3b3\x07\x1b[?62;22c\x1b]4;1;rgb:0101/1111/2222\x1b\\\x1b[1;1R\x1b[1;1R»",
            ]),
            fails_replies(
                Flaw::ClearsReplies,
                &[r"Se esperaba en `replies` «antes\x1b[1;1R» y hay «\x1b[1;1R»"],
            ),
            fails_replies(
                Flaw::RepeatsReply,
                &[
                    r"Después se pidió un fotograma y se dio un `feed` vacío, y `replies` recibió «\x1b[1;1R»",
                ],
            )
            .and_colors(&[
                r"Se esperaba en `replies` «\x1b]11;rgb:b1b1/b2b2/b3b3\x07» y hay «\x1b]10;rgb:a1a1/a2a2/a3a3\x07\x1b]11;rgb:b1b1/b2b2/b3b3\x07»",
            ]),
            fails_replies(
                Flaw::RepeatsReplyAfterSnapshot,
                &[
                    r"Después se pidió un fotograma y se dio un `feed` vacío, y `replies` recibió «\x1b[1;1R»",
                ],
            ),
            fails_replies(
                Flaw::RepeatsReplyAfterDrain,
                &[
                    r"se recogieron los eventos con `drain_events` y se dio un `feed` con «x», y `replies` recibió «\x1b[1;1R»",
                ],
            ),
            fails_replies(
                Flaw::RepliesToText,
                &[
                    r"un `feed` con solo texto, «hola» y un salto de línea, dejó en `replies` «\x1b[0n»",
                ],
            )
            .and_sync(&[r"no la del último fotograma, aunque la retención siga abierta. Se esperaba en `replies` «\x1b[2;3R» y hay «\x1b[0n\x1b[2;3R»"]).and_scroll(&[r"Se esperaba en `replies` nada y hay «\x1b[0n"]),
            fails_replies(
                Flaw::ReplyUsesFrameCursor,
                &[
                    "no la del fotograma",
                    r"Se esperaba en `replies` «\x1b[1;5R» y hay «\x1b[1;3R»",
                ],
            )
            .and_sync(&[r"no la del último fotograma, aunque la retención siga abierta. Se esperaba en `replies` «\x1b[2;3R» y hay «\x1b[1;4R»"]),
            fails_replies(
                Flaw::LateReplyAfterSnapshot,
                &[
                    "se pidió un fotograma y se dio otro `feed`",
                    r"Se esperaba en `replies` «\x1b[1;5R» y hay nada",
                ],
            )
            .and_sync(&[r"no la del último fotograma, aunque la retención siga abierta. Se esperaba en `replies` «\x1b[2;3R» y hay nada"])
            .and_colors(&[
                r"y tras un `feed` con «x», un `feed` con «\x1b]10;?\x07»",
                r"Se esperaba en `replies` «\x1b]10;rgb:d1d1/d2d2/d3d3\x07» y hay nada",
            ]).and_scroll(&["`scroll(By(-3))`", r"Se esperaba en `replies` «\x1b[5;4R» y hay nada"]),
            fails_replies(
                Flaw::LateDeviceAttributesAfterSnapshot,
                &[
                    "y después otro con solo `ESC [ c`, la consulta de atributos del \
                     dispositivo: su respuesta sale en ese mismo `feed`",
                    "de la forma `ESC [ ? … c` y hay nada",
                ],
            ),
            fails_replies(
                Flaw::NoReplyAfterResize,
                &[
                    "se cambió el tamaño de 80x24 a 100x30 con `resize`, sin que el programa \
                     hubiera pedido los avisos de tamaño del modo 2048",
                    r"Se esperaba en `replies` «\x1b[2;3R» y hay nada",
                ],
            )
            .and_colors(&[
                r"tras un `resize` de 20x5 a 30x8, un `feed` con «\x1b]10;?\x07»",
                r"Se esperaba en `replies` «\x1b]10;rgb:a1a1/a2a2/a3a3\x07» y hay nada",
            ]),
            fails_replies(
                Flaw::SwallowsReplyAfterResize,
                &[
                    "se cambió el tamaño de 80x24 a 100x30 con `resize`, sin que el programa \
                     hubiera pedido los avisos de tamaño del modo 2048",
                    r"Se esperaba en `replies` «\x1b[2;3R» y hay nada",
                ],
            )
            .and_colors(&[
                r"tras un `resize` de 20x5 a 30x8, un `feed` con «\x1b]10;?\x07»",
                r"Se esperaba en `replies` «\x1b]10;rgb:a1a1/a2a2/a3a3\x07» y hay nada",
            ]),
            fails_replies(
                Flaw::ResizeResetsParser,
                &[
                    "con un `resize` de 80x24 a 100x30 entre los dos, y con su último byte \
                     tiene que salir la respuesta",
                    r"Se esperaba en `replies` «\x1b[1;1R» y hay nada",
                ],
            ),
            fails_replies(
                Flaw::LateSizeReport,
                &[
                    "El aviso de tamaño lo escribe quien llama a `resize`",
                    r"Se esperaba en `replies` «\x1b[2;3R» y hay «\x1b[48;30;100;480;800t\x1b[2;3R»",
                ],
            ),
            fails_replies(
                Flaw::LateSizeReportSameSize,
                &[
                    "se llamó a `resize` con el tamaño que ya había, 100x30",
                    r"Se esperaba en `replies` «\x1b[4;5R» y hay «\x1b[48;30;100;480;800t\x1b[4;5R»",
                ],
            ),
            fails_replies(
                Flaw::AltScreenReplyUsesMainCursor,
                &[
                    "la respuesta lleva la posición del cursor en la pantalla alternativa",
                    r"Se esperaba en `replies` «\x1b[3;4R» y hay «\x1b[1;3R»",
                ],
            ),
            fails_replies(
                Flaw::NoDeviceAttributesInAltScreen,
                &[
                    "en la pantalla alternativa, un `feed` llevaba solo `ESC [ c`",
                    "de la forma `ESC [ ? … c` y hay nada",
                ],
            ),
            fails_snapshot(
                Flaw::ShortRow,
                &[
                    "en un backend recién creado de 20x5",
                    "la fila 0 trae 19 celdas, cuando su tamaño dice 20 columnas",
                ],
            ).and_sync(&["tras un `feed` con «uno» en un backend recién creado de 20x5, `snapshot(SinceLast)` dio un fotograma que no cumple las invariantes de `Frame`"]).and_tick(&["tras `tick(t0)` y un `feed` con «hola», `snapshot(SinceLast)` dio un fotograma que no cumple las invariantes de `Frame`"])
            .and_colors(&[
                "la fila 0 trae 19 celdas, cuando su tamaño dice 20 columnas",
            ]).and_scroll(&["la fila 0 trae 19 celdas, cuando su tamaño dice 20 columnas"]).and_text(&["la fila 0 trae 19 celdas, cuando su tamaño dice 20 columnas"]),
            fails_snapshot(
                Flaw::PartialFirst,
                &["sin ningún `feed`, el primer `snapshot(SinceLast)` tiene que ser completo"],
            ).and_sync(&["tras un `feed` con «uno» en un backend recién creado de 20x5, el primer `snapshot(SinceLast)` tiene que ser completo"]).and_tick(&["tras `tick(t0)`, un `feed` con «a», el primer `snapshot(SinceLast)` tiene que ser completo"]).and_scroll(&["el primer `snapshot(SinceLast)` tiene que ser completo"]).and_text(&["el primer `snapshot(SinceLast)` tiene que ser completo"]),
            fails_snapshot(
                Flaw::Banner,
                &[r#"sin ningún `feed`, la fila 0 del fotograma tiene que ser "" y es "juguete""#],
            ),
            fails_snapshot(
                Flaw::OneBasedCursor,
                &[
                    "sin ningún `feed`, el cursor tiene que estar en la fila 0, columna 0, y el \
                     fotograma lo pone en la fila 1, columna 1",
                ],
            )
            .and_sync(&["que abre una retención, escribe, desplaza la pantalla y la cierra, `snapshot(SinceLast)` dio un fotograma que no cumple las invariantes de `Frame`", "el cursor está en la fila 5, columna 5, fuera de una pantalla de 20x5"]).and_scroll(&["columna 4, fuera de una pantalla de 20x5"]).and_text(&["el cursor está en la fila 5, columna 14, fuera de una pantalla de 20x5"]),
            fails_snapshot(
                Flaw::AlwaysSyncHeld,
                &[
                    "sin ningún `feed`, el fotograma dice que hay una retención de salida \
                     sincronizada",
                ],
            ).and_sync(&["tras un `feed` con «uno» en un backend recién creado de 20x5, el fotograma dice que hay una retención de salida sincronizada (`sync_held`), y no tiene que haberla"]).and_tick(&["tras `tick(t0)` y un `feed` con «hola», el fotograma dice que hay una retención de salida sincronizada (`sync_held`), y no tiene que haberla"]).and_scroll(&["La retención de salida sincronizada: se esperaba false y hay true."]).and_text(&["La retención de salida sincronizada: se esperaba false y hay true."]),
            fails_snapshot(
                Flaw::LinesFromOne,
                &[
                    "el fotograma dice que su fila 0 es la línea 1 y que se conservan de la 1 a \
                     la 5",
                ],
            ).and_scroll(&["Las líneas: se esperaba que la fila 0 fuera la línea 7 y que se conservaran de la 1 a la 11, y el fotograma dice que su fila 0 es la línea 8 y que se conservan de la 1 a la 12."]).and_text(&[r#"tiene que dar "", y da "u""#]),
            fails_snapshot(
                Flaw::LastLineExclusive,
                &[
                    "el fotograma dice que su fila 0 es la línea 0 y que se conservan de la 0 a \
                     la 5",
                ],
            ).and_scroll(&["Las líneas: se esperaba que la fila 0 fuera la línea 7 y que se conservaran de la 0 a la 11, y el fotograma dice que su fila 0 es la línea 7 y que se conservan de la 0 a la 12."]),
            fails_snapshot(
                Flaw::LineBoundsExclusive,
                &[
                    "sin ningún `feed`, `line_bounds()` dice que se conservan las líneas de la 0 \
                     a la 5, y el fotograma, de la 0 a la 4",
                ],
            ).and_scroll(&["un `resize` de 20x5 a 20x3", "y el fotograma, de la 0 a la 9"]),
            fails_snapshot(
                Flaw::LineBoundsFirstOff,
                &[
                    "sin ningún `feed`, `line_bounds()` dice que se conservan las líneas de la 1 \
                     a la 4, y el fotograma, de la 0 a la 4",
                ],
            ).and_scroll(&["Las líneas: se esperaba que la fila 0 fuera la línea 7 y que se conservaran de la 1 a la 11, y el fotograma dice que su fila 0 es la línea 7 y que se conservan de la 0 a la 11."]).and_text(&[r#"tiene que dar "", y da "u""#]),
            fails_snapshot(
                Flaw::PartialWhenFullAsked,
                &["y «mundo», `snapshot(Full)` dio un fotograma parcial"],
            )
            .and_colors(&[
                "otro `set_default_colors` con otros colores, `snapshot(Full)` dio un fotograma parcial",
            ]).and_scroll(&["y `scroll(By(-1))`, `snapshot(Full)` dio un fotograma parcial"]),
            fails_snapshot(
                Flaw::StaleFrame,
                &[
                    r#"en un backend recién creado de 20x5, la fila 0 del fotograma tiene que ser "hola" y es """#,
                ],
            ).and_sync(&["y después `snapshot(Full)`", r#"La fila 0: se esperaba "" y hay "uno"."#]).and_tick(&["que llega al plazo, lo que suman los fotogramas", r#"La fila 0: se esperaba "" y hay "a"."#])
            .and_colors(&[
                "el `snapshot(Full)` tiene que ser el mismo que antes de esa llamada",
                r#"La fila 0: se esperaba "" y hay "uno dos"."#,
            ]).and_scroll(&["`scroll(By(-1))`", r#"La fila 0: se esperaba "" y hay "L7"."#]).and_text(&[r#"tiene que dar "", y da "u""#]),
            fails_snapshot(
                Flaw::StaleCursor,
                &[
                    "en un backend recién creado de 20x5, el cursor tiene que estar en la fila \
                     0, columna 4, y el fotograma lo pone en la fila 0, columna 0",
                ],
            ).and_sync(&["que la cierra, lo que suman los fotogramas", "El cursor: se esperaba Cursor { x: 0, y: 0,"]).and_tick(&["que llega al plazo, lo que suman los fotogramas", "El cursor: se esperaba Cursor { x: 0, y: 0,"])
            .and_colors(&[
                "el `snapshot(Full)` tiene que ser el mismo que antes de esa llamada",
                "El cursor: se esperaba Cursor { x: 0, y: 0,",
            ]).and_scroll(&["`scroll(By(-1))`", "se esperaba Cursor { x: 0, y: 0, visible: true, shape: Block, blinking: false } y hay Cursor { x: 3, y: 4, visible: false, shape: Block, blinking: false }"]).and_text(&["el fotograma siguiente tiene que traer lo que cambió. El cursor: se esperaba"]),
            fails_snapshot(
                Flaw::FrozenAfterFirstFrame,
                &[r#"y «mundo», la fila 1 del fotograma tiene que ser "mundo" y es """#],
            ).and_sync(&["que la cierra, lo que suman los fotogramas", r#"La fila 1: se esperaba "dos" y hay ""."#]).and_tick(&["que llega al plazo, lo que suman los fotogramas", r#"La fila 0: se esperaba "abc" y hay "a"."#]).and_scroll(&["`scroll(By(-1))`", r#"La fila 0: se esperaba "L6" y hay "L7"."#]).and_text(&[r#"La fila 1: se esperaba "otraaaaaaaaaaaaaaaa" y hay "aaaaaaaaaaaaaaaaaaa"."#]),
            fails_snapshot(
                Flaw::CursorRowStuck,
                &[
                    "y «mundo», el cursor tiene que estar en la fila 1, columna 5, y el \
                     fotograma lo pone en la fila 0, columna 5",
                ],
            ).and_scroll(&["`scroll(By(-1))`", "se esperaba Cursor { x: 3, y: 0, visible: true, shape: Block, blinking: false } y hay Cursor { x: 3, y: 1, visible: true, shape: Block, blinking: false }"]),
            fails_snapshot(
                Flaw::NoScroll,
                &[r#"en un backend de 20x5, la fila 0 del fotograma tiene que ser "4" y es "1""#],
            ).and_scroll(&[r#"La fila 0: se esperaba "L7" y hay "L0"."#]).and_text(&["`text` de la línea 0, columna 0, a la línea 4,"]),
            fails_snapshot(
                Flaw::WrongLineNumbers,
                &["su fila 0 es la línea 0 y que la última es la 4"],
            ).and_scroll(&["Las líneas: se esperaba que la fila 0 fuera la línea 7 y que se conservaran de la 0 a la 11, y el fotograma dice que su fila 0 es la línea 0 y que se conservan de la 0 a la 4."]).and_text(&["«fuera» en la pantalla alternativa"]),
            fails_snapshot(
                Flaw::TopLineStuck,
                &["su fila 0 es la línea 0 y que la última es la 7"],
            ).and_scroll(&["Las líneas: se esperaba que la fila 0 fuera la línea 7 y que se conservaran de la 0 a la 11, y el fotograma dice que su fila 0 es la línea 0 y que se conservan de la 0 a la 11."]).and_text(&["«fuera» en la pantalla alternativa"]),
            fails_snapshot(
                Flaw::LastLineCountsHistoryTwice,
                &["su fila 0 es la línea 3 y que la última es la 10"],
            ).and_scroll(&["Las líneas: se esperaba que la fila 0 fuera la línea 7 y que se conservaran de la 0 a la 11, y el fotograma dice que su fila 0 es la línea 7 y que se conservan de la 0 a la 18."]),
            fails_snapshot(
                Flaw::StaleLineBounds,
                &[
                    "tras un `feed` con ocho líneas",
                    "`line_bounds()` dice que se conservan las líneas de la 0 a la 4, y el \
                     fotograma, de la 0 a la 7",
                ],
            ).and_scroll(&["un `feed` con `ESC [ 3 J` y dos líneas más", "Las líneas: se esperaba que la fila 0 fuera la línea 9 y que se conservaran de la 0 a la 13, y el fotograma dice que su fila 0 es la línea 9 y que se conservan de la 7 a la 13."]).and_text(&["a la línea 5, columna 0 tiene que dar"]),
            fails_snapshot(
                Flaw::HistoryRenumbers,
                &[
                    "tras un `feed` con ocho líneas",
                    "su fila 0 es la línea 2 y que la última es la 6",
                ],
            ).and_scroll(&["Las líneas: se esperaba que la fila 0 fuera la línea 7 y que se conservaran de la 0 a la 11, y el fotograma dice que su fila 0 es la línea 2 y que se conservan de la 0 a la 6."]).and_text(&[r#"tiene que dar "un", y da "uv""#]),
            fails_snapshot(
                Flaw::PartialOnlyLastFeed,
                &[
                    r#"un solo `snapshot(SinceLast)` sumado al fotograma anterior, la fila 0 del fotograma tiene que ser "uno" y es """#,
                ],
            ).and_sync(&["que la cierra, lo que suman los fotogramas", r#"La fila 1: se esperaba "dos" y hay ""."#])
            .and_colors(&[
                "el fotograma de `snapshot(SinceLast)`, aplicado sobre el anterior, tiene que traer lo que cambió antes de la llamada",
                r#"La fila 0: se esperaba "uno dosx" y hay "uno dos"."#,
            ]).and_scroll(&["un `feed` con `ESC [ ? 2026 l`", r#"La fila 0: se esperaba "L4" y hay "L7"."#]),
            fails_snapshot(
                Flaw::EmptyPartialAfterFull,
                &[
                    r#"un `snapshot(SinceLast)` sumado al completo, la fila 1 del fotograma tiene que ser "dos" y es """#,
                ],
            )
            .and_colors(&[
                "el fotograma de `snapshot(SinceLast)`, aplicado sobre el anterior, tiene que traer lo que cambió antes de la llamada",
                r#"La fila 0: se esperaba "uno dosx" y hay "uno dos"."#,
            ]).and_scroll(&["`scroll(Bottom)`", r#"La fila 0: se esperaba "L13" y hay "cambiada"."#]),
            fails_snapshot(
                Flaw::PartialOfAnotherWidth,
                &[
                    "el fotograma de `snapshot(SinceLast)` no se puede aplicar sobre el anterior",
                    "un fotograma parcial de 19x5 no se aplica sobre uno de 20x5",
                ],
            ).and_sync(&["que la cierra, el fotograma de `snapshot(SinceLast)` no se puede aplicar sobre el anterior"]).and_tick(&["que llega al plazo, el fotograma de `snapshot(SinceLast)` no se puede aplicar sobre el anterior"])
            .and_colors(&[
                "un fotograma parcial de 19x5 no se aplica sobre uno de 20x5",
            ]).and_scroll(&["`scroll(By(-1))`", "el fotograma de `snapshot(SinceLast)` no se puede aplicar sobre el anterior: no se puede aplicar el fotograma: un fotograma parcial de 19x5 no se aplica sobre uno de 20x5; tras un cambio de tamaño, el fotograma tiene que ser completo"]).and_text(&["un fotograma parcial de 19x5 no se aplica sobre uno de 20x5"]),
            fails_snapshot(
                Flaw::PartialAfterResize,
                &["un `resize` de 20x5 a 30x8, `snapshot(SinceLast)` tiene que ser completo"],
            ).and_sync(&["un `resize` de 20x5 a 30x8, `snapshot(SinceLast)` tiene que ser completo"]).and_scroll(&["un `resize` de 20x5 a 20x3", "porque las filas del tamaño anterior ya no valen, y es parcial"]),
            fails_snapshot(
                Flaw::ResizeKeepsSize,
                &["un `resize` de 20x5 a 30x8, el fotograma dice que su tamaño es 20x5"],
            ),
            fails_snapshot(
                Flaw::ResizeClearsScreen,
                &[
                    r#"un `resize` de 20x5 a 30x8, la fila 0 del fotograma tiene que ser "hola" y es """#,
                ],
            ),
            fails_snapshot(
                Flaw::StaleLineBoundsAfterResize,
                &[
                    "un `resize` de 20x5 a 30x8, `line_bounds()` dice que se conservan las \
                     líneas de la 0 a la 4, y el fotograma, de la 0 a la 7",
                ],
            ).and_scroll(&["un `resize` de 20x5 a 20x3", "y el fotograma, de la 0 a la 9"]),
            fails_snapshot(
                Flaw::ResizeHomesCursor,
                &[r#"la fila 0 del fotograma tiene que ser "holax" y es "xola""#],
            ),
            fails_snapshot(
                Flaw::PartialForgetsRow,
                &[
                    r#"un solo `snapshot(SinceLast)` sumado al fotograma anterior, la fila 2 del fotograma tiene que ser "dos" y es """#,
                ],
            ).and_sync(&["que la cierra, lo que suman los fotogramas", r#"La fila 2: se esperaba "tres" y hay ""."#]).and_tick(&["que llega al plazo, lo que suman los fotogramas", r#"La fila 0: se esperaba "abc" y hay "a"."#])
            .and_colors(&[
                "el fotograma de `snapshot(SinceLast)`, aplicado sobre el anterior, tiene que traer lo que cambió antes de la llamada",
                r#"La fila 0: se esperaba "uno dosx" y hay "uno dos"."#,
            ]).and_scroll(&["`scroll(By(-1))`", r#"La fila 4: se esperaba "L10" y hay "L11"."#]).and_text(&[r#"La fila 1: se esperaba "otraaaaaaaaaaaaaaaa" y hay "aaaaaaaaaaaaaaaaaaa"."#]),
            fails_snapshot(
                Flaw::NewRowsNotTracked,
                &[
                    "que antes del `resize` no existía",
                    "aplicado sobre el anterior, no da lo mismo que el `snapshot(Full)`",
                    r#"La fila 6: se esperaba "nueva" y hay ""."#,
                ],
            ),
            fails_snapshot(
                Flaw::PartialAfterShrink,
                &["un `resize` de 20x5 a 10x3, `snapshot(SinceLast)` tiene que ser completo"],
            ).and_scroll(&["un `resize` de 20x5 a 20x3", "porque las filas del tamaño anterior ya no valen, y es parcial"]),
            fails_snapshot(
                Flaw::ShrinkKeepsStaleRows,
                &[
                    "un `resize` de 20x5 a 10x3",
                    "sin que se le pida ningún fotograma por el camino",
                    r#"La fila 2: se esperaba "tres" y hay ""."#,
                ],
            ),
            fails_snapshot(
                Flaw::LineBoundsIgnoreShrink,
                &[
                    "un `resize` de 20x5 a 10x3, `line_bounds()` dice que se conservan las \
                     líneas de la 0 a la 4, y el fotograma, de la 0 a la 2",
                ],
            ).and_scroll(&["un `resize` de 20x5 a 20x3", "y el fotograma, de la 0 a la 9"]),
            // Las secuencias, en su orden.
            fails_snapshot(
                Flaw::PartialAfterResizeAndFeed,
                &[
                    r"secuencia «agrandar y escribir antes del fotograma», con un backend de 20x5, tras un `feed` con «hola», un fotograma, un `resize` de 20x5 a 30x8 y un `feed` con «x\x1b[7;1Hnueva»",
                    "`snapshot(SinceLast)` tiene que ser completo, porque el tamaño ya no es \
                     el del fotograma anterior, 20x5, y es parcial",
                ],
            ),
            fails_snapshot(
                Flaw::ResizeFrameMissesLaterFeed,
                &[
                    r"secuencia «encoger y escribir antes del fotograma», con un backend de 20x5, tras un `feed` con «uno\r\ndos\r\ntres», un fotograma, un `resize` de 20x5 a 10x3 y un `feed` con «\r\ncuatro»",
                    "lo que suman los fotogramas de `snapshot(SinceLast)` no da lo mismo que un \
                     backend nuevo",
                    r#"La fila 0: se esperaba "dos" y hay "uno"."#,
                ],
            ),
            fails_snapshot(
                Flaw::PartialAfterRoundTrip,
                &[
                    r"secuencia «dos `resize` que vuelven al tamaño de antes», con un backend de 20x5, tras un `feed` con «\x1b[5;1Hhola», un fotograma, un `resize` de 20x5 a 20x3 y un `resize` de 20x3 a 20x5",
                    "lo que suman los fotogramas de `snapshot(SinceLast)` no da lo mismo que un \
                     backend nuevo",
                    r#"La fila 4: se esperaba "" y hay "hola"."#,
                ],
            ),
            fails_snapshot(
                Flaw::SameSizeResizeDropsChanges,
                &[
                    "secuencia «un `resize` al mismo tamaño entre un `feed` y su fotograma», con \
                     un backend de 20x5, tras un fotograma, un `feed` con «abc» y un `resize` de \
                     20x5 a 20x5",
                    r#"La fila 0: se esperaba "abc" y hay ""."#,
                ],
            ),
            // Los guiones, en su orden: cada guion escrito a mano es el
            // primero en el que cae alguno de estos fallos, así que vaciarlo
            // o quitarlo hace fallar este test.
            fails_snapshot(
                Flaw::CursorNeedsChangedRow,
                &[
                    "guion «texto en trozos», con un backend de 20x5, tras el trozo 3 de 4",
                    "El cursor: se esperaba Cursor { x: 0, y: 1,",
                ],
            ),
            fails_snapshot(
                Flaw::DrainDropsChanges,
                &[
                    "guion «texto en trozos», con un backend de 20x5, tras el trozo 2 de 4",
                    "se recogieron los eventos con `drain_events`",
                    r#"La fila 0: se esperaba "hola" y hay "ho"."#,
                ],
            ),
            fails_snapshot(
                Flaw::LineBoundsDropsChanges,
                &[
                    "guion «texto en trozos», con un backend de 20x5, tras el trozo 2 de 4",
                    "se leyeron las líneas con `line_bounds` y `scrollback_text`",
                    r#"La fila 0: se esperaba "hola" y hay "ho"."#,
                ],
            ).and_scroll(&["`scroll(By(-1))`", r#"La fila 0: se esperaba "L6" y hay "L7"."#]),
            fails_snapshot(
                Flaw::ScrollbackTextDropsChanges,
                &[
                    "guion «texto en trozos», con un backend de 20x5, tras el trozo 2 de 4",
                    "se leyeron las líneas con `line_bounds` y `scrollback_text`",
                    r#"La fila 0: se esperaba "hola" y hay "ho"."#,
                ],
            ),
            fails_snapshot(
                Flaw::EncodeDropsChanges,
                &[
                    "guion «texto en trozos», con un backend de 20x5, tras el trozo 2 de 4",
                    "se codificó una tecla con `encode_input`",
                    r#"La fila 0: se esperaba "hola" y hay "ho"."#,
                ],
            ),
            fails_snapshot(
                Flaw::EraseNotRefreshed,
                &[
                    "guion «sobrescribir y borrar», con un backend de 20x5, tras el trozo 3 de 6",
                    r#"La fila 1: se esperaba "xy" y hay "xygunda"."#,
                ],
            ),
            fails_snapshot(
                Flaw::ScrollMarksOnlyLastRow,
                &[
                    "guion «desplazamiento», con un backend de 10x4, tras el trozo 2 de 4",
                    r#"La fila 0: se esperaba "2" y hay "1"."#,
                ],
            )
            .and_sync(&["que abre una retención, escribe, desplaza la pantalla y la cierra, lo que suman los fotogramas", r#"La fila 0: se esperaba "dos" y hay "uno"."#]).and_scroll(&["un `feed` con la línea 18", r#"La fila 0: se esperaba "L14" y hay "L13"."#]),
            fails_snapshot(
                Flaw::WrapFlagNotRefreshed,
                &[
                    "guion «ajuste automático», con un backend de 10x4, tras el trozo 2 de 3",
                    "La fila 0: se esperaba `wrapped` = true y hay false.",
                ],
            ),
            fails_snapshot(
                Flaw::SnapshotResetsParser,
                &[
                    "guion «secuencia de escape cortada entre dos `feed`», con un backend de \
                     20x5, tras el trozo 2 de 7, que es «[»",
                    r#"La fila 0: se esperaba "ab" y hay "ab["."#,
                ],
            ),
            fails_snapshot(
                Flaw::SnapshotDropsPendingUtf8,
                &[
                    "guion «carácter UTF-8 cortado entre dos `feed`», con un backend de 20x5, \
                     tras el trozo 2 de 10",
                    "La fila 0: se esperaba \"año\" y hay \"a\u{fffd}o\".",
                ],
            ),
            fails_snapshot(
                Flaw::Utf8KeepsTwoBytes,
                &[
                    r"guion «carácter UTF-8 cortado entre dos `feed`», con un backend de 20x5, tras el trozo 10 de 10, que es «\x82e»",
                    "y hay \"año 世b😀c😁d\u{fffd}e\".",
                ],
            ),
            // Las dos filas solo se diferencian en un espacio al final: el
            // mensaje los enseña.
            fails_snapshot(
                Flaw::SpacerHeadNotRefreshed,
                &[
                    "guion «carácter ancho al final de la fila», con un backend de 10x4, tras el \
                     trozo 2 de 4",
                    r#"La fila 0: se esperaba "012345678" y hay "012345678 "."#,
                ],
            ),
            fails_snapshot(
                Flaw::TitleNeedsChangedRow,
                &[
                    r"guion «título», con un backend de 20x5, tras el trozo 5 de 5, que es «\x1b]2;cuatro\x07»",
                    r#"El título: se esperaba "cuatro" y hay "tres"."#,
                ],
            ),
            fails_snapshot(
                Flaw::ModesNeedChangedRow,
                &[
                    r"guion «modos», con un backend de 20x5, tras el trozo 2 de 7, que es «\x1b[?1004h\x1b[?1h»",
                    "Los modos: se esperaba Modes {",
                ],
            ),
            fails_snapshot(
                Flaw::AltScreenSwitchNotRefreshed,
                &[
                    r"guion «modos», con un backend de 20x5, tras el trozo 6 de 7, que es «\x1b[?1049l»",
                    r#"La fila 0: se esperaba "principal" y hay "alternativa"."#,
                ],
            ).and_scroll(&["un `feed` con la entrada en la pantalla alternativa", r#"La fila 1: se esperaba "" y hay "L5"."#]),
            fails_snapshot(
                Flaw::FeedResetsStyle,
                &[
                    r"guion «estilos», con un backend de 20x5, tras el trozo 2 de 5, que es «\x1b[31mB»",
                    "La celda de la fila 0, columna 1: se esperaba Cell {",
                ],
            ),
            fails_snapshot(
                Flaw::StyleNotRefreshed,
                &[
                    "guion «solo cambia el estilo», con un backend de 20x5, tras el trozo 2 de 3",
                    "La celda de la fila 0, columna 0: se esperaba Cell {",
                ],
            ),
            fails_snapshot(
                Flaw::QueryDropsChanges,
                &[
                    "guion «una consulta en mitad del texto», con un backend de 20x5, tras el \
                     trozo 2 de 3",
                    r#"La fila 1: se esperaba "dos" y hay ""."#,
                ],
            ),
            fails_snapshot(
                Flaw::CombiningNotRefreshed,
                &[
                    "guion «U+200B detrás de «a», en otro `feed`, con el modo 2027 como arranca»",
                    r#"La fila 0: se esperaba "a\u{200b}" y hay "a"."#,
                ],
            ),
            fails_snapshot(
                Flaw::CombiningNetChecksModeAtSnapshot,
                &[
                    "guion «U+200B detrás de «a», en otro `feed` que apaga el modo 2027 antes y \
                     lo enciende después», con un backend de 20x5, tras el trozo 2 de 3",
                    r#"La fila 0: se esperaba "a\u{200b}" y hay "a"."#,
                ],
            ),
            fails_snapshot(
                Flaw::CombiningNetOnlyCursorRow,
                &[
                    "guion «U+200B detrás de «a», en otro `feed` que sigue con un salto de \
                     línea, con el modo 2027 apagado», con un backend de 20x5, tras el trozo 2 \
                     de 3",
                    r#"La fila 0: se esperaba "a\u{200b}" y hay "a"."#,
                ],
            ),
            // --- La regla de la retención.
            //
            // Sin retención no hay respuesta de ningún tipo: el fallo se ve
            // también con el plazo.
            fails_sync(
                Flaw::SyncHoldIgnored,
                &[
                    "que abre una retención, oculta el cursor, cambia el título, escribe y \
                     desplaza la pantalla, el fotograma tiene que decir que hay una retención de \
                     salida sincronizada (`sync_held`), y no lo dice",
                ],
            )
            .and_tick(&[
                r"`tick(t0 + 40ms)` y un `feed` con «\x1b[?2026hb», que abre una retención, `next_deadline()` tiene que dar t0 + 190ms y da `None`",
            ]).and_scroll(&["`scroll(By(-3))`", r#"La fila 0: se esperaba "L7" y hay "L4"."#]),
            fails_sync(
                Flaw::HeldFrameBringsRows,
                &[
                    "desplaza la pantalla, lo que suman los fotogramas de `snapshot(SinceLast)` \
                     tiene que ser el último fotograma de antes de la retención",
                    r#"La fila 0: se esperaba "uno" y hay "dos"."#,
                ],
            ).and_scroll(&["`scroll(By(-3))`", r#"La fila 0: se esperaba "L7" y hay "L4"."#]),
            fails_sync(
                Flaw::HeldCursorMoves,
                &[
                    "tiene que ser el último fotograma de antes de la retención",
                    "El cursor: se esperaba Cursor { x: 3, y: 0,",
                    "y hay Cursor { x: 4, y: 4,",
                ],
            ).and_scroll(&["`scroll(Bottom)`", "se esperaba Cursor { x: 3, y: 4, visible: false, shape: Block, blinking: false } y hay Cursor { x: 3, y: 4, visible: true, shape: Block, blinking: false }"]),
            fails_sync(
                Flaw::HeldCursorVisibilityLive,
                &[
                    "oculta el cursor, cambia el título, escribe y desplaza la pantalla, lo que \
                     suman los fotogramas de `snapshot(SinceLast)` tiene que ser el último \
                     fotograma de antes de la retención",
                    "El cursor: se esperaba Cursor { x: 3, y: 0, visible: true,",
                    "y hay Cursor { x: 3, y: 0, visible: false,",
                ],
            ).and_scroll(&["`scroll(Bottom)`", "se esperaba Cursor { x: 3, y: 4, visible: false, shape: Block, blinking: false } y hay Cursor { x: 3, y: 4, visible: true, shape: Block, blinking: false }"]),
            fails_sync(
                Flaw::HeldModesFrozen,
                &[
                    "tiene que ser el último fotograma de antes de la retención, con `sync_held` \
                     y con los modos al día, el 2026 incluido",
                    "Los modos: se esperaba Modes {",
                    "sync_output: false",
                ],
            ).and_scroll(&["durante la retención tiene que verse lo del último fotograma de antes. Los modos"]),
            fails_sync(
                Flaw::HeldFullIsLive,
                &[
                    "y después `snapshot(Full)`, el fotograma tiene que traer las filas del \
                     último fotograma de antes de la retención",
                    r#"La fila 0: se esperaba "uno" y hay "dos"."#,
                ],
            ).and_scroll(&["`scroll(By(-3))` y `snapshot(SinceLast)`, durante la retención", r#"La fila 0: se esperaba "L7" y hay "L4"."#]),
            fails_sync(
                Flaw::HoldDelaysReplies,
                &[
                    "aunque la retención siga abierta",
                    r"Se esperaba en `replies` «\x1b[1;3R» y hay nada",
                ],
            ),
            fails_sync(
                Flaw::HeldReplyUsesFrameCursor,
                &[
                    "tiene que dejar la respuesta en `replies`, con la posición de ese momento y \
                     no la del último fotograma, aunque la retención siga abierta",
                    r"Se esperaba en `replies` «\x1b[2;3R» y hay «\x1b[1;4R»",
                ],
            ),
            // Si no se cierra, el plazo sigue.
            fails_sync(
                Flaw::CloseKeepsHolding,
                &[
                    "que la cierra, el fotograma dice que hay una retención de salida \
                     sincronizada (`sync_held`), y no tiene que haberla",
                ],
            )
            .and_tick(&["que la cierra, `next_deadline()` tiene que dar `None` y da t0 + 150ms"]).and_scroll(&["un `feed` con `ESC [ ? 2026 l`", r#"La fila 0: se esperaba "L4" y hay "L7"."#]),
            // Lo que se pierde se pierde también al vencer.
            fails_sync(
                Flaw::CloseLosesHeldRows,
                &[
                    "que la cierra, lo que suman los fotogramas de `snapshot(SinceLast)` tiene \
                     que traer todo lo alimentado, también lo que llegó durante la retención",
                    r#"La fila 1: se esperaba "dos" y hay ""."#,
                ],
            )
            .and_tick(&[
                "`tick(t0 + 190ms)`, que llega al plazo, lo que suman los fotogramas tiene que \
                 traer todo lo alimentado",
                r#"La fila 0: se esperaba "abc" y hay "a"."#,
            ]).and_scroll(&["un `feed` con `ESC [ ? 2026 l`", r#"La fila 0: se esperaba "L4" y hay "L7"."#]),
            fails_sync(
                Flaw::FullDuringHoldMarksDelivered,
                &[
                    r"otro con `snapshot(Full)` y un `feed` con «\x1b[?2026l\r\ntres», que la cierra, lo que suman los fotogramas de `snapshot(SinceLast)` tiene que traer todo lo alimentado",
                    r#"La fila 1: se esperaba "dos" y hay ""."#,
                ],
            ).and_scroll(&["un `feed` con `ESC [ ? 2026 l`", r#"La fila 0: se esperaba "L4" y hay "L7"."#]),
            // Con un `ESC [ ? 2026 l` en otro `feed`, cierra.
            fails_sync(
                Flaw::SameFeedCloseIgnored,
                &[
                    "que abre una retención, escribe, desplaza la pantalla y la cierra, el \
                     fotograma dice que hay una retención de salida sincronizada (`sync_held`), \
                     y no tiene que haberla",
                ],
            )
            .and_tick(&[
                "que abre una retención y la cierra en el mismo `feed`, `next_deadline()` tiene \
                 que dar `None` y da t0 + 210ms",
            ]),
            fails_sync(
                Flaw::CloseWinsInFeed,
                &[
                    r"«\x1b[?2026hb\x1b[?2026lc\x1b[?2026hd», que abre una retención, la cierra y abre otra, el fotograma tiene que decir que hay una retención",
                ],
            ),
            // Tras vencer, la siguiente apertura es la segunda.
            fails_sync(
                Flaw::HoldsOnlyOnce,
                &[
                    r"«\x1b[?2026hb\x1b[?2026lc\x1b[?2026hd», que abre una retención, la cierra y abre otra, el fotograma tiene que decir que hay una retención",
                ],
            )
            .and_tick(&[
                "que abre otra retención, `next_deadline()` tiene que dar t0 + 450ms y da `None`",
            ]).and_scroll(&["`scroll(Bottom)`", r#"La fila 0: se esperaba "L4" y hay "L7"."#]),
            fails_sync(
                Flaw::ShownOnlyOnFullFrames,
                &[
                    r"un fotograma y un `feed` con «\x1b[?2026he», que abre otra retención, lo que suman los fotogramas tiene que ser el último de antes de la retención",
                    "El cursor: se esperaba Cursor { x: 4, y: 0,",
                    "y hay Cursor { x: 1, y: 0,",
                ],
            ).and_scroll(&["`scroll(Bottom)`", "se esperaba Cursor { x: 3, y: 4, visible: false, shape: Block, blinking: false } y hay Cursor { x: 3, y: 4, visible: true, shape: Block, blinking: false }"]),
            fails_sync(
                Flaw::HeldFirstFrameBlank,
                &[
                    "que abre una retención antes del primer fotograma, el primer fotograma \
                     tiene que traer lo alimentado",
                    r#"La fila 0: se esperaba "hola" y hay ""."#,
                ],
            ),
            fails_sync(
                Flaw::HoldBeforeFirstFrameIsLive,
                &[
                    "el primer fotograma y un `feed` con « mundo», lo que suman los fotogramas \
                     tiene que seguir siendo el primero",
                    r#"La fila 0: se esperaba "hola" y hay "hola mundo"."#,
                ],
            ),
            fails_sync(
                Flaw::SameSizeResizeCloses,
                &[
                    "un `resize` de 20x5 a 20x5, que no cambia el tamaño, el fotograma tiene que \
                     decir que hay una retención de salida sincronizada (`sync_held`), y no lo \
                     dice",
                ],
            )
            .and_tick(&[
                "un `resize` de 20x5 a 20x5, que no cambia el tamaño, `next_deadline()` tiene que \
                 dar t0 + 220ms y da `None`",
            ]),
            fails_sync(
                Flaw::ResizeKeepsHold,
                &[
                    "un `resize` de 20x5 a 30x8, el fotograma dice que hay una retención de \
                     salida sincronizada (`sync_held`), y no tiene que haberla",
                ],
            )
            .and_tick(&[
                "un `resize` de 20x5 a 30x8, `next_deadline()` tiene que dar `None` y da t0 + \
                 220ms",
            ]),
            // El modo sigue puesto tras vencer, y la retención siguiente
            // tampoco se abre.
            fails_sync(
                Flaw::OpensOnlyOnModeChange,
                &[
                    r"un `resize` de 20x5 a 30x8, el fotograma y un `feed` con «\x1b[?2026h\r\ntres», que abre otra retención, el fotograma tiene que decir que hay una retención de salida sincronizada (`sync_held`), y no lo dice",
                ],
            )
            .and_tick(&[
                "que abre otra retención, `next_deadline()` tiene que dar t0 + 450ms y da `None`",
            ]).and_scroll(&["`scroll(Bottom)`", r#"La fila 0: se esperaba "L4" y hay "L7"."#]),
            // --- La regla de `tick`.
            fails_tick(
                Flaw::DeadlineWithoutHold,
                &["tras `tick(t0)`, `next_deadline()` tiene que dar `None` y da t0 + 150ms"],
            ),
            fails_tick(
                Flaw::DeadlineFromFirstTick,
                &[
                    r"`tick(t0 + 40ms)` y un `feed` con «\x1b[?2026hb», que abre una retención, `next_deadline()` tiene que dar t0 + 190ms y da t0 + 150ms",
                ],
            ),
            fails_tick(
                Flaw::DeadlineRestartsOnTick,
                &["`tick(t0 + 100ms)`, `next_deadline()` tiene que dar t0 + 190ms y da t0 + 250ms"],
            ).and_scroll(&["un `tick` con el plazo", r#"La fila 0: se esperaba "L4" y hay "L7"."#]),
            // La regla de la retención da la hora antes de cada `feed`: con
            // este fallo, cada una la vence.
            fails_tick(
                Flaw::ExpiresOnAnyTick,
                &["`tick(t0 + 100ms)`, `next_deadline()` tiene que dar t0 + 190ms y da `None`"],
            )
            .and_sync(&[
                "el primer fotograma y un `feed` con « mundo», el fotograma tiene que decir que \
                 hay una retención de salida sincronizada (`sync_held`), y no lo dice",
            ]),
            fails_tick(
                Flaw::ExpiresOneMsEarly,
                &[
                    "un fotograma y `tick(t0 + 189ms)`, `next_deadline()` tiene que dar t0 + \
                     190ms y da `None`",
                ],
            ),
            fails_tick(
                Flaw::EarlierTickMovesClock,
                &[
                    "`tick(t0 + 300ms)`, que es anterior",
                    "`next_deadline()` tiene que dar t0 + 650ms y da t0 + 450ms",
                ],
            ),
            fails_tick(
                Flaw::EarlierTickReleasesFrames,
                &[
                    "`tick(t0 + 550ms)`, que es anterior, el fotograma tiene que decir que hay una \
                     retención de salida sincronizada (`sync_held`), y no lo dice",
                ],
            ),
            fails_tick(
                Flaw::NeverExpires,
                &[
                    "`tick(t0 + 190ms)`, que llega al plazo, `next_deadline()` tiene que dar \
                     `None` y da t0 + 190ms",
                ],
            ).and_scroll(&["un `tick` con el plazo", r#"La fila 0: se esperaba "L4" y hay "L7"."#]),
            // Tras un cambio de tamaño, el modo 2026 sigue puesto en el
            // juguete.
            fails_tick(
                Flaw::ExpiryKeepsFrameHeld,
                &[
                    "que llega al plazo, el fotograma dice que hay una retención de salida \
                     sincronizada (`sync_held`), y no tiene que haberla",
                ],
            )
            .and_sync(&[
                "un `resize` de 20x5 a 30x8, el fotograma dice que hay una retención de salida \
                 sincronizada (`sync_held`), y no tiene que haberla",
            ]).and_scroll(&["un `tick` con el plazo", r#"La fila 0: se esperaba "L4" y hay "L7"."#]),
            fails_tick(
                Flaw::ExpiryResetsMode,
                &[
                    "que llega al plazo, lo que suman los fotogramas tiene que traer todo lo \
                     alimentado, también lo que llegó durante la retención, y el modo 2026 sigue \
                     puesto",
                    "Los modos: se esperaba Modes {",
                    "sync_output: false",
                ],
            ).and_scroll(&["y un `tick` con el plazo, al acabar la retención", "Los modos"]),
            fails_tick(
                Flaw::HoldResumesAfterExpiry,
                &[
                    "sin otro `ESC [ ? 2026 h`, `next_deadline()` tiene que dar `None` y da t0 + \
                     350ms",
                ],
            ),
            fails_tick(
                Flaw::ExpiredForever,
                &[
                    "que abre otra retención, `next_deadline()` tiene que dar t0 + 450ms y da `None`",
                ],
            ).and_scroll(&["`scroll(Bottom)`", r#"La fila 0: se esperaba "L4" y hay "L7"."#]),
            fails_tick(
                Flaw::ExpiryIgnoresLaterHolds,
                &[
                    r"`tick(t0 + 300ms)` y un `feed` con «\x1b[?2026he», que abre otra retención, el fotograma tiene que decir que hay una retención de salida sincronizada (`sync_held`), y no lo dice",
                ],
            ).and_scroll(&["`scroll(Bottom)`", r#"La fila 0: se esperaba "L4" y hay "L7"."#]),
            fails_tick(
                Flaw::ReopenExtendsHold,
                &[
                    "que la abre otra vez, `next_deadline()` tiene que dar t0 + 150ms y da t0 + \
                     250ms",
                ],
            ),
            fails_tick(
                Flaw::HoldsWithoutTick,
                &[
                    r"sin ningún `tick`, tras un `feed` con «\x1b[?2026hhola», el fotograma dice que hay una retención de salida sincronizada (`sync_held`), y no tiene que haberla",
                ],
            ),
            fails_tick(
                Flaw::CloseKeepsDeadline,
                &["que la cierra, `next_deadline()` tiene que dar `None` y da t0 + 150ms"],
            ),
            fails_tick(
                Flaw::ResizeKeepsDeadline,
                &[
                    "un `resize` de 20x5 a 30x8, `next_deadline()` tiene que dar `None` y da t0 + \
                     220ms",
                ],
            ),
            fails_colors(
                Flaw::IgnoresDefaultColors,
                &[
                    r"en un backend recién creado de 20x5 con unos colores puestos con `set_default_colors`, un `feed` con «\x1b]10;?\x07», la consulta del color del texto, tiene que contestar con el último que se le dio con `set_default_colors`",
                    r"Se esperaba en `replies` «\x1b]10;rgb:a1a1/a2a2/a3a3\x07» y hay nada",
                ],
            ),
            fails_colors(
                Flaw::LateColorReply,
                &[
                    r"en un backend recién creado de 20x5 con unos colores puestos con `set_default_colors`, un `feed` con «\x1b]10;?\x07», la consulta del color del texto, tiene que contestar con el último que se le dio con `set_default_colors`",
                    r"Se esperaba en `replies` «\x1b]10;rgb:a1a1/a2a2/a3a3\x07» y hay nada",
                ],
            ),
            fails_colors(
                Flaw::ColorReplyEightBits,
                &[
                    "con 16 bits por canal",
                    r"Se esperaba en `replies` «\x1b]10;rgb:a1a1/a2a2/a3a3\x07» y hay «\x1b]10;rgb:a1/a2/a3\x07»",
                ],
            ),
            fails_colors(
                Flaw::NoCursorColorReply,
                &[
                    "la consulta del color del cursor",
                    r"Se esperaba en `replies` «\x1b]12;rgb:c1c1/c2c2/c3c3\x07» y hay nada",
                ],
            ),
            fails_colors(
                Flaw::ColorReplyAlwaysBel,
                &[
                    "acabando como la consulta",
                    r"Se esperaba en `replies` «\x1b]10;rgb:a1a1/a2a2/a3a3\x1b\\» y hay «\x1b]10;rgb:a1a1/a2a2/a3a3\x07»",
                ],
            ),
            fails_colors(
                Flaw::AnswersBuiltInPalette,
                &[
                    r"un solo `feed` con las 256 consultas de la paleta, de «\x1b]4;0;?\x07» a «\x1b]4;255;?\x07»",
                    r"En el puesto de la del índice 0 de la paleta se esperaba «\x1b]4;0;rgb:0000/1111/2222\x07» y hay «\x1b]4;0;rgb:0000/0000/0000\x07»",
                ],
            ),
            fails_colors(
                Flaw::PaletteOffByOne,
                &[
                    r"un solo `feed` con las 256 consultas de la paleta, de «\x1b]4;0;?\x07» a «\x1b]4;255;?\x07»",
                    r"En el puesto de la del índice 0 de la paleta se esperaba «\x1b]4;0;rgb:0000/1111/2222\x07» y hay «\x1b]4;0;rgb:0101/1111/2222\x07»",
                ],
            ),
            fails_colors(
                Flaw::OnlyAnsiColors,
                &[
                    r"un solo `feed` con las 256 consultas de la paleta, de «\x1b]4;0;?\x07» a «\x1b]4;255;?\x07»",
                    r"En el puesto de la del índice 16 de la paleta se esperaba «\x1b]4;16;rgb:1010/1111/2222\x07» y hay «\x1b]4;16;rgb:0000/0000/0000\x07»",
                ],
            ),
            fails_colors(
                Flaw::RepeatsLastPaletteReply,
                &[
                    "Detrás de la última no va nada. Se esperaba en `replies` nada",
                    r"y hay «\x1b]4;255;rgb:ffff/1111/2222\x07»",
                ],
            ),
            fails_colors(
                Flaw::PaletteReplyAlwaysBel,
                &[
                    r"las 256 consultas de la paleta, de «\x1b]4;0;?\x1b\\» a «\x1b]4;255;?\x1b\\»",
                    r"se esperaba «\x1b]4;0;rgb:0000/1111/2222\x1b\\» y hay «\x1b]4;0;rgb:0000/1111/2222\x07\x1b»",
                ],
            ),
            fails_colors(
                Flaw::SetColorsChangesFrame,
                &[
                    "otro `set_default_colors` con otros colores, el `snapshot(Full)` tiene que ser el mismo que antes de esa llamada, porque el fotograma no lleva los colores resueltos",
                    "La celda de la fila 0, columna 0:",
                    "fg: Rgb(209, 210, 211)",
                ],
            ),
            fails_colors(
                Flaw::SetColorsWritesNotice,
                &[
                    "otro `set_default_colors` con otros colores, un `feed` con «x», que no lleva ninguna consulta",
                    r"Se esperaba en `replies` nada y hay «\x1b[?997;1n»",
                ],
            ),
            fails_colors(
                Flaw::KeepsFirstColors,
                &[
                    "otro `set_default_colors` con otros colores",
                    r"Se esperaba en `replies` «\x1b]10;rgb:d1d1/d2d2/d3d3\x07» y hay «\x1b]10;rgb:a1a1/a2a2/a3a3\x07»",
                ],
            ),
            fails_colors(
                Flaw::LaterColorsKeepGrays,
                &[
                    r"otro `set_default_colors` con otros colores, y tras un `feed` con «x», un solo `feed` con las 256 consultas de la paleta, de «\x1b]4;0;?\x07» a «\x1b]4;255;?\x07»",
                    r"En el puesto de la del índice 232 de la paleta se esperaba «\x1b]4;232;rgb:3333/e8e8/4444\x07» y hay «\x1b]4;232;rgb:e8e8/1111/2222\x07»",
                ],
            ),
            fails_colors(
                Flaw::SetColorsDropsChanges,
                &[
                    "tras un `feed` con «x», sin pedir ningún fotograma, y otro `set_default_colors`",
                    "el fotograma de `snapshot(SinceLast)`, aplicado sobre el anterior, tiene que traer lo que cambió antes de la llamada",
                    r#"La fila 0: se esperaba "uno dosx" y hay "uno dos"."#,
                ],
            ),
            fails_colors(
                Flaw::AnswersUnfinishedQuery,
                &[
                    r"uno con «\x1b]11;?» y otro con «\x07», y con el primero la consulta no está entera",
                    r"Se esperaba en `replies` nada y hay «\x1b]11;rgb:b1b1/b2b2/b3b3\x07»",
                ],
            ),
            fails_colors(
                Flaw::SplitTerminatorLosesQuery,
                &[
                    r"uno con «\x1b]11;?\x1b» y otro con «\\», y con el segundo tiene que salir la respuesta",
                    r"Se esperaba en `replies` «\x1b]11;rgb:b1b1/b2b2/b3b3\x1b\\» y hay nada",
                ],
            ),
            fails_colors(
                Flaw::SetColorsDropsSplitQuery,
                &[
                    r"la consulta del color del fondo llegaba partida en dos `feed`, uno con «\x1b» y otro con «]11;?\x07», y entre los dos hubo otro `set_default_colors` con otros colores",
                    r"Se esperaba en `replies` «\x1b]11;rgb:e1e1/e2e2/e3e3\x07» y hay nada",
                ],
            ),
            fails_colors(
                Flaw::IgnoresHashColors,
                &[
                    r"\x1b]10;#123456\x07",
                    "tiene que contestar con el que puso el programa",
                    r"Se esperaba en `replies` «\x1b]10;rgb:1212/3434/5656\x07» y hay «\x1b]10;rgb:a1a1/a2a2/a3a3\x07»",
                ],
            ),
            fails_colors(
                Flaw::IgnoresSlashColors,
                &[
                    r"\x1b]10;rgb:fe/dc/ba\x1b\\",
                    "tiene que contestar con el que puso el programa",
                    r"Se esperaba en `replies` «\x1b]10;rgb:fefe/dcdc/baba\x07» y hay «\x1b]10;rgb:1212/3434/5656\x07»",
                ],
            ),
            fails_colors(
                Flaw::IgnoresColorsEndingInSt,
                &[
                    r"\x1b]10;rgb:fe/dc/ba\x1b\\",
                    "tiene que contestar con el que puso el programa",
                    r"Se esperaba en `replies` «\x1b]10;rgb:fefe/dcdc/baba\x07» y hay «\x1b]10;rgb:1212/3434/5656\x07»",
                ],
            ),
            fails_colors(
                Flaw::ProgramChangesOnlyAnsi,
                &[
                    "la consulta del índice 200 de la paleta, tiene que contestar con el que puso el programa",
                    r"Se esperaba en `replies` «\x1b]4;200;rgb:0f0f/2f2f/4f4f\x07» y hay «\x1b]4;200;rgb:c8c8/1111/2222\x07»",
                ],
            ),
            fails_colors(
                Flaw::RepliesToColorChange,
                &[
                    "que no lleva ninguna consulta",
                    r"Se esperaba en `replies` nada y hay «\x1b]10;rgb:1212/3434/5656\x07",
                ],
            ),
            fails_colors(
                Flaw::SetColorsDropsProgramColors,
                &[
                    "y otro `set_default_colors` con otros colores",
                    "tiene que contestar con el que puso el programa",
                    r"Se esperaba en `replies` «\x1b]10;rgb:fefe/dcdc/baba\x07» y hay «\x1b]10;rgb:d1d1/d2d2/d3d3\x07»",
                ],
            ),
            fails_colors(
                Flaw::ProgramPaletteBlocksDefaults,
                &[
                    "y otro `set_default_colors` con otros colores",
                    "la consulta del índice 3 de la paleta, tiene que contestar con el último que se le dio",
                    r"Se esperaba en `replies` «\x1b]4;3;rgb:3333/0303/4444\x07» y hay «\x1b]4;3;rgb:0303/1111/2222\x07»",
                ],
            ),
            fails_colors(
                Flaw::SameColorIsNotAChange,
                &[
                    r"tras un `feed` con «\x1b]10;#a1a2a3\x07",
                    "la consulta del color del texto, tiene que contestar con el que puso el programa",
                    r"Se esperaba en `replies` «\x1b]10;rgb:a1a1/a2a2/a3a3\x07» y hay «\x1b]10;rgb:d1d1/d2d2/d3d3\x07»",
                ],
            ),
            fails_colors(
                Flaw::RepliesToColorReset,
                &[
                    r"un `feed` con «\x1b]104;1\x07», que no lleva ninguna consulta",
                    r"Se esperaba en `replies` nada y hay «\x1b]4;1;rgb:3333/0101/4444\x07»",
                ],
            ),
            fails_colors(
                Flaw::IgnoresResetsEndingInSt,
                &[
                    r"y tras un `feed` con «\x1b]104;1\x1b\\», un `feed` con «\x1b]4;1;?\x07»",
                    r"Se esperaba en `replies` «\x1b]4;1;rgb:3333/0101/4444\x07» y hay «\x1b]4;1;rgb:abab/cdcd/efef\x07»",
                ],
            ),
            fails_colors(
                Flaw::ResetOneColorResetsAll,
                &[
                    r"y tras un `feed` con «\x1b]104;1\x07», un `feed` con «\x1b]4;2;?\x07», la consulta del índice 2 de la paleta, tiene que contestar con el que puso el programa",
                    r"Se esperaba en `replies` «\x1b]4;2;rgb:0101/0202/0303\x07» y hay «\x1b]4;2;rgb:3333/0202/4444\x07»",
                ],
            ),
            fails_colors(
                Flaw::ResetsToFirstColors,
                &[
                    r"y tras un `feed` con «\x1b]104;1\x07», un `feed` con «\x1b]4;1;?\x07», la consulta del índice 1 de la paleta, tiene que contestar con el último que se le dio con `set_default_colors`",
                    r"Se esperaba en `replies` «\x1b]4;1;rgb:3333/0101/4444\x07» y hay «\x1b]4;1;rgb:0101/1111/2222\x07»",
                ],
            ),
            fails_colors(
                Flaw::ResetListOnlyFirst,
                &[
                    r"y tras un `feed` con «\x1b]104;1;200\x07», un `feed` con «\x1b]4;200;?\x07»",
                    r"Se esperaba en `replies` «\x1b]4;200;rgb:3333/c8c8/4444\x07» y hay «\x1b]4;200;rgb:0f0f/2f2f/4f4f\x07»",
                ],
            ),
            fails_colors(
                Flaw::PaletteResetIgnored,
                &[
                    r"y tras un `feed` con «\x1b]104\x07», un `feed` con «\x1b]4;1;?\x07»",
                    r"Se esperaba en `replies` «\x1b]4;1;rgb:3333/0101/4444\x07» y hay «\x1b]4;1;rgb:abab/cdcd/efef\x07»",
                ],
            ),
            fails_colors(
                Flaw::PaletteResetOnlyAnsi,
                &[
                    r"y tras un `feed` con «\x1b]104\x07», un `feed` con «\x1b]4;200;?\x07»",
                    r"Se esperaba en `replies` «\x1b]4;200;rgb:3333/c8c8/4444\x07» y hay «\x1b]4;200;rgb:0f0f/2f2f/4f4f\x07»",
                ],
            ),
            fails_colors(
                Flaw::DynamicResetsIgnored,
                &[
                    r"y tras un `feed` con «\x1b]110\x07», un `feed` con «\x1b]10;?\x07»",
                    r"Se esperaba en `replies` «\x1b]10;rgb:d1d1/d2d2/d3d3\x07» y hay «\x1b]10;rgb:1212/3434/5656\x07»",
                ],
            ),
            fails_colors(
                Flaw::DynamicResetRestoresAll,
                &[
                    r"y tras un `feed` con «\x1b]110\x07», un `feed` con «\x1b]11;?\x07», la consulta del color del fondo, tiene que contestar con el que puso el programa",
                    r"Se esperaba en `replies` «\x1b]11;rgb:6565/4343/2121\x07» y hay «\x1b]11;rgb:e1e1/e2e2/e3e3\x07»",
                ],
            ),
            fails_colors(
                Flaw::DynamicResetsClearPalette,
                &[
                    r"y tras un `feed` con «\x1b]110\x07», un `feed` con «\x1b]4;1;?\x07», la consulta del índice 1 de la paleta, tiene que contestar con el que puso el programa",
                    r"Se esperaba en `replies` «\x1b]4;1;rgb:abab/cdcd/efef\x07» y hay «\x1b]4;1;rgb:3333/0101/4444\x07»",
                ],
            ),
            fails_colors(
                Flaw::BackgroundResetRestoresText,
                &[
                    r"y tras un `feed` con «\x1b]111\x07», un `feed` con «\x1b]10;?\x07», la consulta del color del texto, tiene que contestar con el que puso el programa",
                    r"Se esperaba en `replies` «\x1b]10;rgb:1212/3434/5656\x07» y hay «\x1b]10;rgb:d1d1/d2d2/d3d3\x07»",
                ],
            ),
            fails_colors(
                Flaw::CursorResetRestoresAll,
                &[
                    r"y tras un `feed` con «\x1b]112\x07», un `feed` con «\x1b]10;?\x07», la consulta del color del texto, tiene que contestar con el que puso el programa",
                    r"Se esperaba en `replies` «\x1b]10;rgb:1212/3434/5656\x07» y hay «\x1b]10;rgb:d1d1/d2d2/d3d3\x07»",
                ],
            ),
            fails_colors(
                Flaw::CursorResetIgnored,
                &[
                    r"y tras un `feed` con «\x1b]112\x07», un `feed` con «\x1b]12;?\x07»",
                    r"Se esperaba en `replies` «\x1b]12;rgb:f1f1/f2f2/f3f3\x07» y hay «\x1b]12;rgb:0a0a/0b0b/0c0c\x07»",
                ],
            ),
            fails_colors(
                Flaw::SplitColorChangeLost,
                &[
                    r"y tras un cambio de color partido en dos `feed`, uno con «\x1b» y otro con «]11;#5a6b7c\x07»",
                    r"Se esperaba en `replies` «\x1b]11;rgb:5a5a/6b6b/7c7c\x07» y hay «\x1b]11;rgb:b1b1/b2b2/b3b3\x07»",
                ],
            ),
            fails_colors(
                Flaw::SplitColorResetLost,
                &[
                    r"y tras un reinicio de color partido en dos `feed`, uno con «\x1b» y otro con «]111\x07»",
                    r"Se esperaba en `replies` «\x1b]11;rgb:b1b1/b2b2/b3b3\x07» y hay «\x1b]11;rgb:5a5a/6b6b/7c7c\x07»",
                ],
            ),
            fails_colors(
                Flaw::ColorReplyAtEndOfFeed,
                &[
                    "cada una con el color que había en el momento de su consulta",
                    r"Se esperaba en `replies` «\x1b]10;rgb:a1a1/a2a2/a3a3\x07\x1b]10;rgb:1212/3434/5656\x07» y hay «\x1b]10;rgb:1212/3434/5656\x07\x1b]10;rgb:1212/3434/5656\x07»",
                ],
            ),
            fails_colors(
                Flaw::ColorRepliesAfterOthers,
                &[
                    "mezcla consultas de color con otras, tiene que contestarlas en el orden en que llegaron",
                    r"y hay «\x1b[1;1R\x1b[?62;22c\x1b[1;1R\x1b]11;rgb:b1b1/b2b2/b3b3\x07\x1b]4;1;rgb:0101/1111/2222\x1b\\»",
                ],
            ),
            fails_colors(
                Flaw::RepliesToFullReset,
                &[
                    r"un `feed` con «\x1bc», que no lleva ninguna consulta",
                    r"Se esperaba en `replies` nada y hay «\x1b[?62;22c»",
                ],
            ),
            fails_colors(
                Flaw::FullResetKeepsProgramColors,
                &[
                    r"y tras un `feed` con «\x1bc», un `feed` con «\x1b]10;?\x07»",
                    r"Se esperaba en `replies` «\x1b]10;rgb:d1d1/d2d2/d3d3\x07» y hay «\x1b]10;rgb:1212/3434/5656\x07»",
                ],
            ),
            fails_colors(
                Flaw::FullResetKeepsPalette,
                &[
                    r"y tras un `feed` con «\x1bc», un `feed` con «\x1b]4;1;?\x07»",
                    r"Se esperaba en `replies` «\x1b]4;1;rgb:3333/0101/4444\x07» y hay «\x1b]4;1;rgb:abab/cdcd/efef\x07»",
                ],
            ),
            fails_colors(
                Flaw::FullResetOnlyAnsi,
                &[
                    r"y tras un `feed` con «\x1bc», un `feed` con «\x1b]4;200;?\x07»",
                    r"Se esperaba en `replies` «\x1b]4;200;rgb:3333/c8c8/4444\x07» y hay «\x1b]4;200;rgb:0f0f/2f2f/4f4f\x07»",
                ],
            ),
            fails_colors(
                Flaw::SplitFullResetKeepsColors,
                &[
                    r"y tras un `feed` con «\x1b», y tras un `feed` con «c», un `feed` con «\x1b]10;?\x07»",
                    r"Se esperaba en `replies` «\x1b]10;rgb:d1d1/d2d2/d3d3\x07» y hay «\x1b]10;rgb:1212/3434/5656\x07»",
                ],
            ),
            fails_colors(
                Flaw::FullResetToFirstColors,
                &[
                    r"y tras un `feed` con «\x1bc», un `feed` con «\x1b]10;?\x07»",
                    r"Se esperaba en `replies` «\x1b]10;rgb:d1d1/d2d2/d3d3\x07» y hay «\x1b]10;rgb:a1a1/a2a2/a3a3\x07»",
                ],
            ),
            fails_colors(
                Flaw::FullResetAtEndOfFeed,
                &[
                    r"y tras un `feed` con «\x1bc\x1b]11;#5a6b7c\x07», un `feed` con «\x1b]11;?\x07», la consulta del color del fondo, tiene que contestar con el que puso el programa",
                    r"Se esperaba en `replies` «\x1b]11;rgb:5a5a/6b6b/7c7c\x07» y hay «\x1b]11;rgb:e1e1/e2e2/e3e3\x07»",
                ],
            ),
            fails_colors(
                Flaw::QueryAfterFullResetSeesOldColors,
                &[
                    "que lleva `ESC c` y detrás unas consultas de color, tiene que contestarlas con los últimos colores que se le dieron",
                    r"Se esperaba en `replies` «\x1b]10;rgb:d1d1/d2d2/d3d3\x07\x1b]11;",
                    r"y hay «\x1b]10;rgb:1212/3434/5656\x07\x1b]11;",
                ],
            ),
            fails_colors(
                Flaw::ResizeForgetsDefaultColors,
                &[
                    r"tras un `resize` de 20x5 a 30x8, un `feed` con «\x1b]10;?\x07»",
                    r"Se esperaba en `replies` «\x1b]10;rgb:a1a1/a2a2/a3a3\x07» y hay nada",
                ],
            ),
            fails_colors(
                Flaw::ResizeForgetsProgramColors,
                &[
                    r"y tras un `resize` de 30x8 a 10x3, un `feed` con «\x1b]11;?\x07», la consulta del color del fondo, tiene que contestar con el que puso el programa",
                    r"Se esperaba en `replies` «\x1b]11;rgb:9898/7676/5454\x07» y hay «\x1b]11;rgb:b1b1/b2b2/b3b3\x07»",
                ],
            ),
            fails_colors(
                Flaw::NoColorResetAfterResize,
                &[
                    r"y tras un `resize` de 30x8 a 10x3, y tras un `feed` con «\x1b]111\x07\x1b]104\x07», un `feed` con «\x1b]11;?\x07»",
                    r"Se esperaba en `replies` «\x1b]11;rgb:b1b1/b2b2/b3b3\x07» y hay «\x1b]11;rgb:9898/7676/5454\x07»",
                ],
            ),
            fails_scroll(
                Flaw::ScrollIgnored,
                &["`scroll(By(-1))`", r#"La fila 0: se esperaba "L6" y hay "L7"."#],
            ),
            fails_scroll(
                Flaw::ScrollStopsBeforeTheOldest,
                &["`scroll(To(0))`", r#"La fila 0: se esperaba "L0" y hay "L1"."#],
            ),
            fails_scroll(
                Flaw::ScrollNeverReachesTheScreen,
                &["`scroll(To(18446744073709551615))`", r#"La fila 0: se esperaba "L7" y hay "L6"."#],
            ),
            fails_scroll(
                Flaw::ScrollBringsNoRows,
                &["`scroll(By(-1))`", r#"La fila 0: se esperaba "L6" y hay "L7"."#],
            ),
            fails_scroll(
                Flaw::HistoryWithoutStyle,
                &["y `scroll(By(-1))`, lo que suman", "La celda de la fila 0, columna 0", "fg: Indexed(7)"],
            ),
            fails_scroll(
                Flaw::CursorSeenAwayFromItsLine,
                &["`scroll(By(-1))`", "se esperaba Cursor { x: 3, y: 4, visible: false, shape: Block, blinking: false } y hay Cursor { x: 3, y: 4, visible: true, shape: Block, blinking: false }"],
            ),
            fails_scroll(
                Flaw::LineBoundsFollowTheView,
                &["`scroll(By(-1))`", "`line_bounds()` tiene que seguir diciendo que se conservan las líneas de la 0 a la 11, y dice que de la 0 a la 10"],
            ).and_text(&["y `scroll(By(-1))`, `text` de la línea 3"]),
            fails_scroll(
                Flaw::ScrollbackTextFollowsTheView,
                &["`scroll(By(-3))`", r#"`scrollback_text` tiene que seguir dando "L0\nL1\nL2\nL3\nL4\nL5\nL6\nL7\nL8\nL9\nL10\nL11", y da "L0\nL1\nL2\nL3\nL4\nL5\nL6\nL7\nL8""#],
            ),
            fails_scroll(
                Flaw::ReplyFollowsTheView,
                &["`scroll(By(-3))`", r"Se esperaba en `replies` «\x1b[5;4R» y hay «\x1b[8;4R»"],
            ),
            fails_scroll(
                Flaw::ScrollRingsTheBell,
                &["`scroll(By(-3))`", "`drain_events` tiene que estar vacío, y da [Bell]"],
            ),
            fails_scroll(
                Flaw::CursorIgnoresTheView,
                &["`scroll(By(-1))`", "se esperaba Cursor { x: 3, y: 4, visible: false, shape: Block, blinking: false } y hay Cursor { x: 3, y: 4, visible: true, shape: Block, blinking: false }"],
            ),
            fails_scroll(
                Flaw::ChangesIgnoreTheView,
                &["un `feed` con un cambio en la fila 0 de la pantalla", r#"La fila 1: se esperaba "cambiada" y hay "L7"."#],
            ),
            fails_scroll(
                Flaw::OutputReturnsToTheScreen,
                &["un `feed` con un cambio en la fila 0 de la pantalla", r#"La fila 0: se esperaba "L6" y hay "cambiada"."#],
            ),
            fails_scroll(
                Flaw::OutputMovesTheView,
                &["un `feed` con la línea 12", r#"La fila 0: se esperaba "L6" y hay "cambiada"."#],
            ),
            fails_scroll(
                Flaw::EvictionReturnsToTheScreen,
                &["un `feed` con las líneas 16 a 17", r#"La fila 0: se esperaba "L11" y hay "L13"."#],
            ),
            fails_scroll(
                Flaw::ClearedHistoryKeepsTheView,
                &["un `feed` con `ESC [ 3 J` y dos líneas más", r#"La fila 0: se esperaba "L9" y hay "L7"."#],
            ),
            fails_scroll(
                Flaw::ResizeReturnsToTheScreen,
                &["un `resize` de 20x5 a 20x3", r#"y está la 7, que dice "L7""#],
            ),
            fails_scroll(
                Flaw::AltScreenShowsHistory,
                &["un `feed` con la entrada en la pantalla alternativa", r#"La fila 0: se esperaba "fuera" y hay "L4"."#],
            ),
            fails_scroll(
                Flaw::AltScreenForgetsTheView,
                &["un `feed` con la salida de la pantalla alternativa", r#"La fila 0: se esperaba "L4" y hay "L7"."#],
            ),
            fails_scroll(
                Flaw::BottomIgnoredInAltScreen,
                &["un `feed` con la salida de la pantalla alternativa", r#"La fila 0: se esperaba "L7" y hay "L4"."#],
            ),
            fails_scroll(
                Flaw::ScrollBreaksTheHold,
                &["`scroll(By(-3))`", r#"La fila 0: se esperaba "L7" y hay "L4"."#],
            ),
            fails_scroll(
                Flaw::ScrollLostDuringTheHold,
                &["un `feed` con `ESC [ ? 2026 l`", r#"La fila 0: se esperaba "L4" y hay "L7"."#],
            ),
            fails_scroll(
                Flaw::CloseReturnsToTheScreen,
                &["un `feed` con `ESC [ ? 2026 l`", r#"La fila 0: se esperaba "L4" y hay "L7"."#],
            ),
            fails_text(
                Flaw::TextNeedsTheOrder,
                &["`text` de la línea 0, columna 1, a la línea 0, columna 0", r#"tiene que dar "un", y da """#],
            ),
            fails_text(
                Flaw::TextWithoutTheLastCell,
                &["`text` de la línea 0, columna 0, a la línea 0, columna 0", r#"tiene que dar "u", y da """#],
            ),
            fails_text(
                Flaw::TextSplitsWideChars,
                &["`text` de la línea 3, columna 1, a la línea 3, columna 1", r#"tiene que dar "漢", y da """#],
            ),
            fails_text(
                Flaw::TextTakesTheNextWideChar,
                &["`text` de la línea 5, columna 19, a la línea 0, columna 0", r#"aaa", y da "#, r#"aaa漢""#],
            ),
            fails_text(
                Flaw::TextBreaksWrappedLines,
                &["`text` de la línea 0, columna 0, a la línea 2, columna 0", r#"tiene que dar "uno dos\nabcdefghijklmnopqrstu", y da "uno dos\nabcdefghijklmnopqrst\nu""#],
            ),
            fails_text(
                Flaw::TextNeedsBothCells,
                &["`text` de la línea 7, columna 1, a la línea 18446744073709551615, columna 0", r#"tiene que dar "cho\n  nueve  diez", y da """#],
            ),
            fails_text(
                Flaw::TextFollowsTheView,
                &["y `scroll(By(-1))`, `text` de la línea 3, columna 1, a la línea 8, columna 8", r#"ocho\n  nueve", y da "#],
            ),
            fails_text(
                Flaw::TextDropsChanges,
                &["y después de leer su texto", "el fotograma siguiente tiene que traer lo que cambió", r#"La fila 1: se esperaba "otra"#],
            ),
            fails_text(
                Flaw::TextReadsTheMainScreen,
                &["«fuera» en la pantalla alternativa", r#"tiene que dar "  fuera", y da "#],
            ),
        ]
    }

    /// Cada fallo del juguete incumple las reglas que dice su fila, en la
    /// comprobación que le toca, y cumple las demás. La tabla los lleva
    /// todos: un fallo nuevo sin su fila hace fallar este test.
    #[test]
    fn cada_fallo_del_juguete_cae_en_su_comprobacion_y_solo_en_su_regla() {
        let cases = cases();
        let listed: Vec<Flaw> = cases.iter().map(|case| case.flaw).collect();
        assert_eq!(
            listed,
            Flaw::ALL,
            "la tabla lleva todos los fallos, en su orden"
        );

        let mut wrong = Vec::new();
        for case in &cases {
            let flaw = case.flaw;
            let results = [
                (replies_from_first_byte(toy(Some(flaw))), case.replies),
                (
                    snapshot_reflects_everything_fed(toy(Some(flaw))),
                    case.snapshot,
                ),
                (sync_hold_delivers_no_new_rows(toy(Some(flaw))), case.sync),
                (tick_expires_sync_hold(toy(Some(flaw))), case.tick),
                (
                    color_queries_use_default_colors(toy(Some(flaw))),
                    case.colors,
                ),
                (scroll_moves_only_what_is_seen(toy(Some(flaw))), case.scroll),
                (
                    text_between_cells_is_what_is_written(toy(Some(flaw))),
                    case.text,
                ),
            ];
            let rules = [
                REPLIES_RULE,
                SNAPSHOT_RULE,
                SYNC_RULE,
                TICK_RULE,
                COLORS_RULE,
                SCROLL_RULE,
                TEXT_RULE,
            ];
            for (rule, (result, expected)) in rules.into_iter().zip(results) {
                match (result, expected) {
                    (Ok(()), None) => {}
                    (Ok(()), Some(_)) => {
                        wrong.push(format!("{flaw:?} cumple «{rule}», y la incumple"));
                    }
                    (Err(violation), None) => wrong.push(format!(
                        "{flaw:?} incumple «{rule}», y la cumple: {violation}"
                    )),
                    (Err(violation), Some(parts)) => {
                        assert_eq!(violation.rule(), rule, "{flaw:?}");
                        let message = violation.to_string();
                        for part in parts {
                            if !message.contains(part) {
                                wrong.push(format!("{flaw:?}: falta «{part}» en: {message}"));
                            }
                        }
                    }
                }
            }
        }
        assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
    }

    // --- Fallos de la regla del fotograma ----------------------------------

    #[test]
    fn un_fotograma_que_va_por_detras_incumple_la_regla_del_fotograma() {
        let message = snapshot_failure(Flaw::StaleFrame);
        assert_mentions(
            &message,
            &[
                "«`snapshot` refleja todo lo alimentado»",
                "tras un `feed` con «hola» en un backend recién creado de 20x5",
                r#"la fila 0 del fotograma tiene que ser "hola" y es """#,
            ],
        );
    }

    #[test]
    fn el_fotograma_atrasado_de_la_nota_0004_la_incumple() {
        let message = snapshot_failure(Flaw::CombiningNotRefreshed);
        assert_mentions(
            &message,
            &[
                "guion «U+200B detrás de «a», en otro `feed`, con el modo 2027 como arranca»",
                r"tras el trozo 2 de 3, que es «\xe2\x80\x8b»",
                "después de cada trozo no da lo mismo que uno nuevo",
                r#"La fila 0: se esperaba "a\u{200b}" y hay "a"."#,
            ],
        );
        // Los cinco textos fallan, cada uno por su cuenta.
        for (text, base, mark) in LATE_FRAME_TEXTS {
            let violation = snapshot_reflects_script(
                toy(Some(Flaw::CombiningNotRefreshed)),
                GridSize::new(20, 5).unwrap(),
                &[base.as_bytes(), mark.as_bytes(), b"b"],
            )
            .unwrap_err();
            assert_mentions(&violation.to_string(), &["tras el trozo 2 de 3"]);
            // Y en un solo `feed`, que es donde el fallo no se ve, pasan.
            let together = [base, mark, "b"].concat();
            assert_eq!(
                snapshot_reflects_script(
                    toy(Some(Flaw::CombiningNotRefreshed)),
                    GridSize::new(20, 5).unwrap(),
                    &[together.as_bytes()],
                ),
                Ok(()),
                "{text}"
            );
        }
    }

    #[test]
    fn un_parcial_que_olvida_una_fila_la_incumple() {
        let message = snapshot_failure(Flaw::PartialForgetsRow);
        assert_mentions(
            &message,
            &[
                "tras un fotograma, un `feed` con «uno» y un salto de línea, otro `feed` con \
                 un salto de línea y «dos»",
                "un solo `snapshot(SinceLast)` sumado al fotograma anterior",
                r#"la fila 2 del fotograma tiene que ser "dos" y es """#,
            ],
        );
        // Y con un guion propio.
        let violation = snapshot_reflects_script(
            toy(Some(Flaw::PartialForgetsRow)),
            GridSize::new(10, 3).unwrap(),
            &[b"uno", b"\r\ndos"],
        )
        .unwrap_err();
        assert_mentions(
            &violation.to_string(),
            &[
                "con un backend de 10x3, tras el trozo 2 de 2",
                "los fotogramas de `snapshot(SinceLast)`, aplicados uno sobre otro",
                r#"La fila 1: se esperaba "dos" y hay ""."#,
            ],
        );
    }

    #[test]
    fn un_parcial_tras_un_cambio_de_tamano_la_incumple() {
        let message = snapshot_failure(Flaw::PartialAfterResize);
        assert_mentions(
            &message,
            &[
                "un `resize` de 20x5 a 30x8",
                "`snapshot(SinceLast)` tiene que ser completo",
                "y es parcial",
            ],
        );
    }

    #[test]
    fn un_primer_fotograma_parcial_la_incumple() {
        let message = snapshot_failure(Flaw::PartialFirst);
        assert_mentions(
            &message,
            &[
                "en un backend recién creado de 20x5, sin ningún `feed`",
                "el primer `snapshot(SinceLast)` tiene que ser completo",
                "y es parcial",
            ],
        );
        // Con un guion propio lo dice la comprobación del guion.
        let violation = snapshot_reflects_script(
            toy(Some(Flaw::PartialFirst)),
            GridSize::new(10, 3).unwrap(),
            &[b"uno"],
        )
        .unwrap_err();
        assert_mentions(
            &violation.to_string(),
            &[
                "con un backend de 10x3, antes del primer trozo",
                "el primer `snapshot(SinceLast)` tiene que ser completo",
            ],
        );
    }

    #[test]
    fn un_parcial_que_solo_trae_el_ultimo_feed_la_incumple() {
        let message = snapshot_failure(Flaw::PartialOnlyLastFeed);
        assert_mentions(
            &message,
            &[
                "tras un fotograma, un `feed` con «uno» y un salto de línea, otro `feed` con \
                 un salto de línea y «dos»",
                r#"la fila 0 del fotograma tiene que ser "uno" y es """#,
            ],
        );
        // Con un guion propio lo ve el backend al que se le piden los
        // fotogramas cada varios trozos, y solo ese: con un fotograma tras
        // cada trozo, el fallo no se nota.
        let violation = snapshot_reflects_script(
            toy(Some(Flaw::PartialOnlyLastFeed)),
            GridSize::new(10, 3).unwrap(),
            &[b"uno\r\n", b"dos\r\n", b"tres"],
        )
        .unwrap_err();
        assert_mentions(
            &violation.to_string(),
            &[
                r"con un backend de 10x3, tras el trozo 2 de 3, que es «dos\r\n»",
                "se le pide un `snapshot(SinceLast)` cada dos o tres trozos, y no tras cada uno",
                r#"La fila 0: se esperaba "uno" y hay ""."#,
            ],
        );
        // El último trozo también se mira, aunque no toque por la cuenta.
        let violation = snapshot_reflects_script(
            toy(Some(Flaw::PartialOnlyLastFeed)),
            GridSize::new(10, 4).unwrap(),
            &[b"u", b"no", b"\r\ndos\r\n", b"tres"],
        )
        .unwrap_err();
        assert_mentions(
            &violation.to_string(),
            &[
                "tras el trozo 4 de 4, que es «tres»",
                "cada dos o tres trozos",
                r#"La fila 1: se esperaba "dos" y hay ""."#,
            ],
        );
        // Y el quinto: con siete trozos, el fallo se ve ahí, antes de los dos
        // últimos, que no escriben nada.
        let violation = snapshot_reflects_script(
            toy(Some(Flaw::PartialOnlyLastFeed)),
            GridSize::new(10, 5).unwrap(),
            &[b"", b"a", b"\r\nb", b"\r\nc", b"\r\nd", b"", b""],
        )
        .unwrap_err();
        assert_mentions(
            &violation.to_string(),
            &[
                r"tras el trozo 5 de 7, que es «\r\nd»",
                "cada dos o tres trozos",
                r#"La fila 1: se esperaba "b" y hay ""."#,
            ],
        );
    }

    #[test]
    fn un_parcial_vacio_tras_un_completo_la_incumple() {
        let message = snapshot_failure(Flaw::EmptyPartialAfterFull);
        assert_mentions(
            &message,
            &[
                "tras un `feed` con «uno», un `snapshot(Full)`, otro `feed` con un salto de \
                 línea y «dos»",
                r#"la fila 1 del fotograma tiene que ser "dos" y es """#,
            ],
        );
        // Con un guion propio lo ve el backend al que se le alternan los dos
        // tipos de fotograma, y solo ese.
        let violation = snapshot_reflects_script(
            toy(Some(Flaw::EmptyPartialAfterFull)),
            GridSize::new(10, 3).unwrap(),
            &[b"uno", b"\r\ndos"],
        )
        .unwrap_err();
        assert_mentions(
            &violation.to_string(),
            &[
                "con un backend de 10x3, tras el trozo 2 de 2",
                "se le pide un `snapshot(Full)` tras un trozo y un `snapshot(SinceLast)` tras \
                 el siguiente",
                r#"La fila 1: se esperaba "dos" y hay ""."#,
            ],
        );
    }

    #[test]
    fn un_cambio_de_tamano_que_encoge_tambien_pide_un_fotograma_completo() {
        let message = snapshot_failure(Flaw::PartialAfterShrink);
        assert_mentions(
            &message,
            &[
                "otro `feed` con «tres» en la tercera y un `resize` de 20x5 a 10x3",
                "`snapshot(SinceLast)` tiene que ser completo",
                "y es parcial",
            ],
        );
        // Al agrandar, ese backend lo hace bien: solo falla al encoger.
        let mut backend =
            ToyBackend::with_flaw(GridSize::new(20, 5).unwrap(), Flaw::PartialAfterShrink);
        backend.snapshot(SnapshotKind::Full).unwrap();
        let cell = CellPixels::new(8, 16).unwrap();
        backend.resize(GridSize::new(30, 8).unwrap(), cell).unwrap();
        assert!(backend.snapshot(SnapshotKind::SinceLast).unwrap().full);
        backend.resize(GridSize::new(10, 3).unwrap(), cell).unwrap();
        assert!(!backend.snapshot(SnapshotKind::SinceLast).unwrap().full);
    }

    #[test]
    fn un_backend_de_otro_tamano_que_el_pedido_la_incumple() {
        let violation = snapshot_reflects_everything_fed(|_| {
            Ok(Box::new(ToyBackend::new(GridSize::new(80, 24).unwrap())))
        })
        .unwrap_err();
        assert_eq!(violation.rule(), SNAPSHOT_RULE);
        assert_mentions(
            violation.detail(),
            &[
                "en un backend recién creado de 20x5, sin ningún `feed`",
                "el fotograma dice que su tamaño es 80x24",
            ],
        );
    }

    #[test]
    fn el_estilo_solo_tambien_cuenta_como_cambio() {
        let message = snapshot_failure(Flaw::StyleNotRefreshed);
        assert_mentions(
            &message,
            &[
                "guion «solo cambia el estilo», con un backend de 20x5",
                r"tras el trozo 2 de 3, que es «\r\x1b[1;31mA»",
                "después de cada trozo no da lo mismo que uno nuevo",
                "La celda de la fila 0, columna 0: se esperaba Cell {",
            ],
        );
        // El guion deja el texto como estaba: solo cambia cómo se pinta.
        let scripts = built_in_scripts();
        let script = scripts
            .iter()
            .find(|script| script.name == "solo cambia el estilo")
            .unwrap();
        let mut backend = ToyBackend::new(GridSize::new(script.cols, script.rows).unwrap());
        let mut styles = Vec::new();
        for chunk in &script.chunks {
            backend.feed(chunk, &mut Vec::new()).unwrap();
            let frame = backend.snapshot(SnapshotKind::Full).unwrap();
            assert_eq!(frame.rows[0].text().trim_end(), "A");
            let cell = &frame.rows[0].cells[0];
            styles.push((cell.fg, cell.attrs));
        }
        assert_ne!(styles[0], styles[1]);
        assert_eq!(styles[0], styles[2]);
    }

    #[test]
    fn un_fotograma_mal_formado_la_incumple() {
        let message = snapshot_failure(Flaw::ShortRow);
        assert_mentions(
            &message,
            &[
                "en un backend recién creado de 20x5",
                "no cumple las invariantes de `Frame`",
                "la fila 0 trae 19 celdas, cuando su tamaño dice 20 columnas",
            ],
        );
    }

    #[test]
    fn numerar_mal_las_lineas_la_incumple() {
        let message = snapshot_failure(Flaw::WrongLineNumbers);
        assert_mentions(
            &message,
            &[
                "tras un `feed` con ocho líneas",
                "la fila 0 es la línea 3 y la última línea es la 7",
                "su fila 0 es la línea 0 y que la última es la 4",
            ],
        );
    }

    #[test]
    fn olvidar_media_secuencia_entre_dos_feed_la_incumple() {
        let message = snapshot_failure(Flaw::ForgetsSplitSequences);
        assert_mentions(
            &message,
            &[
                "guion «secuencia de escape cortada entre dos `feed`»",
                "tras el trozo 2 de 7, que es «[»",
                r#"La fila 0: se esperaba "ab" y hay "ab["."#,
            ],
        );
        // Un carácter cortado, lo mismo.
        let violation = snapshot_reflects_script(
            toy(Some(Flaw::ForgetsSplitSequences)),
            GridSize::new(10, 2).unwrap(),
            &[b"a\xc3", b"\xb1"],
        )
        .unwrap_err();
        assert_mentions(
            &violation.to_string(),
            &["tras el trozo 2 de 2", r#"se esperaba "añ""#],
        );
    }

    // --- Las piezas --------------------------------------------------------

    #[test]
    fn un_guion_vacio_o_de_un_solo_trozo_se_cumple() {
        let size = GridSize::new(10, 3).unwrap();
        assert_eq!(snapshot_reflects_script(toy(None), size, &[]), Ok(()));
        assert_eq!(snapshot_reflects_script(toy(None), size, &[b""]), Ok(()));
        assert_eq!(
            snapshot_reflects_script(toy(None), size, &[b"hola\r\n", b"", b"mundo"]),
            Ok(())
        );
    }

    /// El juguete correcto, sin `set_default_colors` ni `scroll`: se queda con
    /// las implementaciones por defecto del trait. Con `feed_fails`, su `feed`
    /// falla siempre.
    struct OnlyRequired {
        toy: ToyBackend,
        feed_fails: bool,
    }

    impl OnlyRequired {
        fn new(size: GridSize) -> Self {
            Self {
                toy: ToyBackend::new(size),
                feed_fails: false,
            }
        }

        fn failing(size: GridSize) -> Self {
            Self {
                feed_fails: true,
                ..Self::new(size)
            }
        }
    }

    impl TerminalBackend for OnlyRequired {
        fn feed(&mut self, bytes: &[u8], replies: &mut Vec<u8>) -> crate::Result<()> {
            if self.feed_fails {
                return Err(Error::new("feed", "se acabó la memoria"));
            }
            self.toy.feed(bytes, replies)
        }
        fn resize(&mut self, size: GridSize, cell_px: CellPixels) -> crate::Result<()> {
            self.toy.resize(size, cell_px)
        }
        fn snapshot(&mut self, kind: SnapshotKind) -> crate::Result<Frame> {
            self.toy.snapshot(kind)
        }
        fn encode_input(&mut self, ev: &crate::InputEvent, out: &mut Vec<u8>) -> crate::Result<()> {
            self.toy.encode_input(ev, out)
        }
        fn drain_events(&mut self) -> Vec<crate::TermEvent> {
            self.toy.drain_events()
        }
        fn next_deadline(&self) -> Option<std::time::Instant> {
            self.toy.next_deadline()
        }
        fn tick(&mut self, now: std::time::Instant) {
            self.toy.tick(now);
        }
        fn set_color_scheme(&mut self, scheme: crate::ColorScheme) -> crate::Result<()> {
            self.toy.set_color_scheme(scheme)
        }
        fn line_bounds(&self) -> crate::LineBounds {
            self.toy.line_bounds()
        }
        fn scrollback_text(&self, range: crate::LineRange) -> String {
            self.toy.scrollback_text(range)
        }
    }

    #[test]
    fn un_backend_que_no_se_puede_crear_o_que_falla_se_dice_con_su_error() {
        let violation = replies_from_first_byte(|_| {
            Err(Error::new("crear el terminal", "no está la biblioteca"))
        })
        .unwrap_err();
        assert_eq!(violation.rule(), REPLIES_RULE);
        assert_mentions(
            violation.detail(),
            &[
                "no se pudo crear un backend de 80x24",
                "«crear el terminal»",
                "no está la biblioteca",
            ],
        );

        let violation = snapshot_reflects_everything_fed(|_| {
            Err(Error::new("crear el terminal", "no está la biblioteca"))
        })
        .unwrap_err();
        assert_eq!(violation.rule(), SNAPSHOT_RULE);
        assert_mentions(violation.detail(), &["no se pudo crear un backend de 20x5"]);

        let violation = sync_hold_delivers_no_new_rows(|_| {
            Err(Error::new("crear el terminal", "no está la biblioteca"))
        })
        .unwrap_err();
        assert_eq!(violation.rule(), SYNC_RULE);
        assert_mentions(
            violation.detail(),
            &[
                "no se pudo crear un backend de 20x5",
                "no está la biblioteca",
            ],
        );

        let violation = tick_expires_sync_hold(|_| {
            Err(Error::new("crear el terminal", "no está la biblioteca"))
        })
        .unwrap_err();
        assert_eq!(violation.rule(), TICK_RULE);
        assert_mentions(
            violation.detail(),
            &[
                "no se pudo crear un backend de 20x5",
                "no está la biblioteca",
            ],
        );

        let violation = color_queries_use_default_colors(|_| {
            Err(Error::new("crear el terminal", "no está la biblioteca"))
        })
        .unwrap_err();
        assert_eq!(violation.rule(), COLORS_RULE);
        assert_mentions(
            violation.detail(),
            &[
                "no se pudo crear un backend de 20x5",
                "no está la biblioteca",
            ],
        );

        let violation = scroll_moves_only_what_is_seen(|_| {
            Err(Error::new("crear el terminal", "no está la biblioteca"))
        })
        .unwrap_err();
        assert_eq!(violation.rule(), SCROLL_RULE);
        assert_mentions(
            violation.detail(),
            &[
                "no se pudo crear un backend de 20x5",
                "no está la biblioteca",
            ],
        );

        // Un backend que se crea y luego falla en `feed`.
        let violation =
            snapshot_reflects_everything_fed(|size| Ok(Box::new(OnlyRequired::failing(size))))
                .unwrap_err();
        assert_mentions(
            violation.detail(),
            &["`feed` falló con los bytes «hola»", "se acabó la memoria"],
        );
        let violation =
            sync_hold_delivers_no_new_rows(|size| Ok(Box::new(OnlyRequired::failing(size))))
                .unwrap_err();
        assert_eq!(violation.rule(), SYNC_RULE);
        assert_mentions(
            violation.detail(),
            &["`feed` falló con los bytes «uno»", "se acabó la memoria"],
        );
        let violation =
            tick_expires_sync_hold(|size| Ok(Box::new(OnlyRequired::failing(size)))).unwrap_err();
        assert_eq!(violation.rule(), TICK_RULE);
        assert_mentions(
            violation.detail(),
            &["`feed` falló con los bytes «hola»", "se acabó la memoria"],
        );
    }

    /// Un backend que no implementa `set_default_colors`, `scroll` ni `text`
    /// pasa las cuatro primeras reglas y falla en la primera comprobación de las
    /// otras tres, con el error de la implementación por defecto.
    #[test]
    fn un_backend_con_las_implementaciones_por_defecto_solo_incumple_sus_tres_reglas() {
        let new_backend = |size| -> crate::Result<Box<dyn TerminalBackend>> {
            Ok(Box::new(OnlyRequired::new(size)))
        };
        replies_from_first_byte(new_backend).unwrap();
        snapshot_reflects_everything_fed(new_backend).unwrap();
        sync_hold_delivers_no_new_rows(new_backend).unwrap();
        tick_expires_sync_hold(new_backend).unwrap();

        let violation = color_queries_use_default_colors(new_backend).unwrap_err();
        assert_eq!(violation.rule(), COLORS_RULE);
        assert_eq!(
            violation.detail(),
            "en un backend recién creado de 20x5, antes del primer `feed`, `set_default_colors` \
             tiene que aceptar los colores del tema y falló: el núcleo de terminal falló en \
             «poner los colores por defecto»: este backend no los admite"
        );

        let violation = scroll_moves_only_what_is_seen(new_backend).unwrap_err();
        assert_eq!(violation.rule(), SCROLL_RULE);
        assert_eq!(
            violation.detail(),
            "en un backend de 20x5, tras un `feed` con las líneas 0 a 11, `snapshot(SinceLast)` y \
             `scroll(By(-1))`, `scroll` falló: el núcleo de terminal falló en «mover la pantalla \
             por el historial»: este backend no lo admite"
        );

        let violation = text_between_cells_is_what_is_written(new_backend).unwrap_err();
        assert_eq!(violation.rule(), TEXT_RULE);
        assert_eq!(
            violation.detail(),
            "en un backend de 20x5, tras un `feed` con nueve líneas, `text` de la línea 0, \
             columna 0, a la línea 0, columna 0 falló: el núcleo de terminal falló en «leer el \
             texto entre dos celdas»: este backend no lo admite"
        );
    }

    /// Los guiones de un corpus pueden abrir retenciones, como las sesiones
    /// reales: sin `tick`, un backend que cumple la regla de `tick` no
    /// retiene, y el guion se compara como si no las hubiera.
    #[test]
    fn un_guion_con_retenciones_se_compara_como_si_no_las_hubiera() {
        let size = GridSize::new(20, 5).unwrap();
        let chunks: [&[u8]; 4] = [
            b"uno",
            b"\x1b[?2026h\r\ndos",
            b"\r\ntres\x1b[?2026l",
            b"\x1b[?2026h\r\ncuatro",
        ];
        assert_eq!(snapshot_reflects_script(toy(None), size, &chunks), Ok(()));
        // Uno que retiene sin hora no lo cumple: la retención no deja ver
        // lo alimentado.
        let violation =
            snapshot_reflects_script(toy(Some(Flaw::HoldsWithoutTick)), size, &chunks).unwrap_err();
        assert_eq!(violation.rule(), SNAPSHOT_RULE);
        assert_mentions(violation.detail(), &["tras el trozo 2 de 4"]);
    }

    /// Las horas de los mensajes se cuentan desde t0.
    #[test]
    fn las_horas_se_ensenan_desde_el_origen() {
        let t0 = Instant::now() + Duration::from_secs(1);
        assert_eq!(show_deadline(t0, None), "`None`");
        assert_eq!(show_deadline(t0, Some(t0)), "t0 + 0ns");
        assert_eq!(
            show_deadline(t0, Some(t0 + Duration::from_millis(190))),
            "t0 + 190ms"
        );
        assert_eq!(
            show_deadline(t0, Some(t0 + Duration::from_micros(150_500))),
            "t0 + 150.5ms"
        );
        assert_eq!(
            show_deadline(t0, Some(t0 - Duration::from_millis(20))),
            "t0 - 20ms"
        );
    }

    #[test]
    fn el_fallo_se_lee_igual_con_display_que_con_debug() {
        let violation = replies_from_first_byte(toy(Some(Flaw::LateReply))).unwrap_err();
        assert_eq!(format!("{violation:?}"), violation.to_string());
        assert!(
            violation
                .to_string()
                .starts_with("contrato de `TerminalBackend` incumplido, «las respuestas")
        );
        assert!(violation.to_string().ends_with(violation.detail()));
        let boxed: Box<dyn std::error::Error> = Box::new(violation.clone());
        assert_eq!(boxed.to_string(), violation.to_string());
    }

    #[test]
    fn la_diferencia_entre_dos_fotogramas_dice_donde_esta() {
        let size = GridSize::new(4, 2).unwrap();
        let base = Frame::blank(size);
        assert_eq!(difference(&base, &base), None);

        // `full` no cuenta, ni el orden de las tablas de una fila.
        let mut other = base.clone();
        other.full = false;
        assert_eq!(difference(&base, &other), None);
        let mut one = base.clone();
        one.rows[0].links = vec!["a:".to_owned(), "b:".to_owned()];
        one.rows[0].cells[0].link = 1;
        one.rows[0].cells[1].link = 2;
        let mut two = one.clone();
        two.rows[0].links.reverse();
        two.rows[0].cells[0].link = 2;
        two.rows[0].cells[1].link = 1;
        assert_ne!(one, two);
        assert_eq!(difference(&one, &two), None);

        let changed = |change: fn(&mut Frame)| {
            let mut other = Frame::blank(GridSize::new(4, 2).unwrap());
            change(&mut other);
            difference(&Frame::blank(GridSize::new(4, 2).unwrap()), &other).unwrap()
        };
        assert_eq!(
            changed(|frame| frame.rows[1].cells[2].ch = 'x'),
            r#"La fila 1: se esperaba "" y hay "  x"."#
        );
        assert!(
            changed(|frame| frame.rows[1].cells[2].bg = crate::Color::Indexed(3))
                .starts_with("La celda de la fila 1, columna 2: se esperaba Cell {")
        );
        assert!(
            changed(|frame| {
                frame.rows[0].cells[1].link = 1;
                frame.rows[0].links.push("https://example.com/".to_owned());
            })
            .ends_with(r#"con el grafema None y el enlace Some("https://example.com/")."#)
        );
        assert_eq!(
            changed(|frame| frame.rows[0].wrapped = true),
            "La fila 0: se esperaba `wrapped` = false y hay true."
        );
        assert!(changed(|frame| frame.cursor.x = 3).starts_with("El cursor: "));
        assert!(changed(|frame| frame.modes.alt_screen = true).starts_with("Los modos: "));
        assert!(changed(|frame| frame.sync_held = true).starts_with("La retención"));
        assert_eq!(
            changed(|frame| frame.title = "t".to_owned()),
            r#"El título: se esperaba "" y hay "t"."#
        );
        assert!(changed(|frame| frame.top_line = 1).starts_with("Las líneas: "));
        assert!(changed(|frame| frame.lines.last = 9).starts_with("Las líneas: "));
        assert!(
            changed(|frame| {
                frame.rows.pop();
            })
            .starts_with("Las filas: se esperaban 2 y hay 1.")
        );
        assert!(
            changed(|frame| frame.rows[1].y = 0).starts_with("Las filas: se esperaba la fila 1")
        );
        assert!(
            changed(|frame| *frame = Frame::blank(GridSize::new(5, 2).unwrap()))
                .starts_with("El tamaño: se esperaba 4x2 y hay 5x2.")
        );

        // Cada campo de una celda cuenta por sí solo, aunque el texto de la
        // fila sea el mismo.
        let cell_changes: [fn(&mut Frame); 6] = [
            |frame| frame.rows[1].cells[2].width = CellWidth::Wide,
            |frame| frame.rows[1].cells[2].fg = crate::Color::Indexed(1),
            |frame| frame.rows[1].cells[2].attrs = crate::CellAttrs::BOLD,
            |frame| frame.rows[1].cells[2].underline = crate::Underline::Curly,
            |frame| frame.rows[1].cells[2].underline_color = crate::Color::Indexed(1),
            |frame| {
                // El mismo texto, pero dicho con un grafema.
                frame.rows[1].graphemes.push(" ".to_owned());
                frame.rows[1].cells[2].grapheme = 1;
            },
        ];
        for (index, change) in cell_changes.into_iter().enumerate() {
            let mut other = base.clone();
            change(&mut other);
            assert_eq!(other.rows[1].text(), base.rows[1].text(), "cambio {index}");
            let message = difference(&base, &other).unwrap();
            assert!(
                message.starts_with("La celda de la fila 1, columna 2: se esperaba Cell {"),
                "cambio {index}: {message}"
            );
        }
        // El carácter de una celda que lleva grafema no sale en el texto de
        // la fila, y también cuenta.
        let mut with_grapheme = base.clone();
        with_grapheme.rows[0].graphemes.push("e\u{301}".to_owned());
        with_grapheme.rows[0].cells[1].grapheme = 1;
        with_grapheme.rows[0].cells[1].ch = 'e';
        let mut other = with_grapheme.clone();
        other.rows[0].cells[1].ch = 'x';
        assert_eq!(other.rows[0].text(), with_grapheme.rows[0].text());
        assert!(
            difference(&with_grapheme, &other)
                .unwrap()
                .starts_with("La celda de la fila 0, columna 1: ")
        );
        // Una celda de relleno de más no cambia el texto, y sí la fila.
        let mut other = base.clone();
        other.rows[0].cells.push(Cell {
            width: CellWidth::SpacerTail,
            ..Cell::default()
        });
        assert_eq!(other.rows[0].text(), base.rows[0].text());
        assert_eq!(
            difference(&base, &other).unwrap(),
            "La fila 0: se esperaban 4 celdas y hay 5."
        );
    }

    #[test]
    fn los_bytes_se_ensenan_con_sus_escapes() {
        assert_eq!(show(b""), "nada");
        assert_eq!(show(b"hola"), "«hola»");
        assert_eq!(show(b"\x1b[6n\r\n\xc3\xb1"), r"«\x1b[6n\r\n\xc3\xb1»");
    }
}
