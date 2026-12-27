//! Un backend de juguete, solo para los tests de este crate.
//!
//! Es un terminal muy pequeño, escrito aquí entero: entiende lo justo para
//! que las funciones del contrato común tengan algo que comprobar. Con
//! [`ToyBackend::new`] cumple el contrato. Con [`ToyBackend::with_flaw`] lo
//! incumple a propósito de una manera concreta, y así se ve que las
//! funciones del contrato pillan cada fallo y lo explican.
//!
//! Qué entiende: texto en UTF-8 con ajuste automático, retorno de carro,
//! salto de línea con desplazamiento e historial, retroceso y campana;
//! caracteres anchos y caracteres que se pegan a la celda anterior; `CSI n`
//! (posición del cursor), `CSI c` (atributos del dispositivo), `CSI H`,
//! `CSI K`, `CSI J` (con `3`, borra el historial), `CSI m` y los modos
//! `CSI ? h` y `CSI ? l` de [`Modes`],
//! con la retención del modo 2026 y su plazo, que lleva con [`SyncHold`];
//! `OSC 0`, `OSC 2` (título) y `OSC 7` (directorio); y los colores: `OSC 4`,
//! `10`, `11` y `12`, con `?` o con un color, sus reinicios `OSC 104`, `110`,
//! `111` y `112`, y `ESC c`, que aquí solo reinicia los colores. Las teclas
//! siguen la regla de entrada: en win32-input-mode van con
//! [`encode_win32_key`], y si no, en un formato clásico mínimo. No es
//! referencia de nada: lo que hace un terminal de verdad lo dicen los
//! backends reales y su corpus.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use tg_types::GridSize;

use crate::{
    Cell, CellAttrs, CellPixels, CellWidth, Color, ColorScheme, Cursor, CursorShape, Frame,
    FrameRow, InputConfig, InputEvent, Key, KeyAction, KeyEncoding, LineBounds, LineRange, Modes,
    MouseTracking, Palette, Result, Rgb, SYNC_HOLD_TIMEOUT, Scroll, SnapshotKind, SyncHold,
    TermEvent, TerminalBackend, TerminalColors, TextSpan, encode_win32_key, in_band_size_report,
    key_encoding,
};

/// Los dos finales de un OSC: BEL y ST (`ESC \`).
const BEL: &[u8] = b"\x07";
const ST: &[u8] = b"\x1b\\";

/// Líneas de historial que conserva el backend de juguete si no se dice otra
/// cosa.
const DEFAULT_HISTORY: usize = 1000;

/// Un historial tan corto que ya rota con las ocho líneas que escribe el
/// contrato en una pantalla de cinco filas.
pub(crate) const SHORT_HISTORY: usize = 2;

/// Declara [`Flaw`] y, con las mismas variantes, [`Flaw::ALL`]: así un fallo
/// nuevo no se puede quedar fuera de los tests que los recorren todos.
macro_rules! flaws {
    ($($(#[$doc:meta])* $name:ident,)+) => {
        /// Una manera concreta de incumplir el contrato común.
        ///
        /// Cada una hace fallar una comprobación del módulo `contract`, y
        /// un test de ese módulo dice cuál y con qué mensaje.
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub(crate) enum Flaw {
            $($(#[$doc])* $name,)+
        }

        impl Flaw {
            /// Todos los fallos, en el orden en que se declaran.
            pub(crate) const ALL: &'static [Flaw] = &[$(Flaw::$name,)+];
        }
    };
}

flaws! {
    // --- Fallos contra «las respuestas salen en `replies` desde el primer
    // --- byte», en el orden de sus comprobaciones.

    /// La respuesta a una consulta sale en el `feed` siguiente.
    LateReply,
    /// La respuesta a la consulta de posición del cursor sale dos veces en
    /// su `feed`.
    DuplicatesReply,
    /// No contesta a `CSI c`.
    NoDeviceAttributes,
    /// Contesta a `CSI c` sin el `c` del final.
    MalformedDeviceAttributes,
    /// Olvida la secuencia de escape o el carácter que quedó a medias al
    /// acabar un `feed`. Incumple la regla de las respuestas y la del
    /// fotograma.
    ForgetsSplitSequences,
    /// Contesta a las consultas al acabar el `feed`, todas con el cursor
    /// donde quedó al final.
    RepliesAtEndOfFeed,
    /// `feed` vacía `replies` antes de escribir.
    ClearsReplies,
    /// La respuesta sale en su `feed` y otra vez en el siguiente.
    RepeatsReply,
    /// `snapshot` vuelve a poner en cola la última respuesta, que sale otra
    /// vez en el `feed` siguiente.
    RepeatsReplyAfterSnapshot,
    /// `drain_events` vuelve a poner en cola la última respuesta, que sale
    /// otra vez en el siguiente `feed` que traiga algún byte.
    RepeatsReplyAfterDrain,
    /// Cada salto de línea deja en `replies` un informe de estado que nadie
    /// pidió.
    RepliesToText,
    /// Desde que se pide el primer fotograma, la posición del cursor se
    /// contesta con la del último fotograma, no con la del momento.
    ReplyUsesFrameCursor,
    /// Desde que se pide el primer fotograma, las respuestas salen en el
    /// `feed` siguiente.
    LateReplyAfterSnapshot,
    /// Desde que se pide el primer fotograma, la respuesta a `CSI c` sale en
    /// el `feed` siguiente. La de la posición del cursor, no.
    LateDeviceAttributesAfterSnapshot,
    /// Tras un cambio de tamaño deja de contestar.
    NoReplyAfterResize,
    /// Tras un cambio de tamaño sin el modo 2048, descarta la primera
    /// respuesta: la toma por el aviso de tamaño que su núcleo habría
    /// escrito con el modo puesto.
    SwallowsReplyAfterResize,
    /// Un cambio de tamaño olvida la secuencia de escape o el carácter que
    /// quedó a medias al acabar el `feed` anterior.
    ResizeResetsParser,
    /// Con el modo 2048 puesto, el aviso de tamaño de un `resize` se guarda
    /// y sale por `replies` en el `feed` siguiente.
    LateSizeReport,
    /// Con el modo 2048 puesto, un `resize` que no cambia el tamaño guarda
    /// el aviso de tamaño, que sale por `replies` en el `feed` siguiente.
    LateSizeReportSameSize,
    /// En la pantalla alternativa contesta a la posición del cursor con la
    /// que tenía en la principal.
    AltScreenReplyUsesMainCursor,
    /// En la pantalla alternativa no contesta a `CSI c`.
    NoDeviceAttributesInAltScreen,

    // --- Fallos contra «`snapshot` refleja todo lo alimentado», en el orden
    // --- de sus comprobaciones.

    /// A cada fila le falta la última celda.
    ShortRow,
    /// El primer `SinceLast` de un backend recién creado es parcial.
    PartialFirst,
    /// Un backend recién creado ya tiene texto en la pantalla.
    Banner,
    /// El cursor del fotograma cuenta desde 1.
    OneBasedCursor,
    /// El fotograma dice siempre que hay una retención de salida
    /// sincronizada.
    AlwaysSyncHeld,
    /// Las líneas se numeran desde la 1, en el fotograma y en
    /// `line_bounds()`.
    LinesFromOne,
    /// La última línea es la siguiente a la última de verdad, en el
    /// fotograma y en `line_bounds()`.
    LastLineExclusive,
    /// `line_bounds()` da como última línea la siguiente a la última; el
    /// fotograma, no.
    LineBoundsExclusive,
    /// `line_bounds()` da como primera línea la siguiente a la primera; el
    /// fotograma, no.
    LineBoundsFirstOff,
    /// Con `Full` da un fotograma parcial, salvo la primera vez.
    PartialWhenFullAsked,
    /// El fotograma va un `snapshot` por detrás de lo alimentado.
    StaleFrame,
    /// El cursor del fotograma es el del fotograma anterior.
    StaleCursor,
    /// Lo que se alimenta después del primer fotograma no llega a los
    /// siguientes.
    FrozenAfterFirstFrame,
    /// El cursor del fotograma está siempre en la fila 0.
    CursorRowStuck,
    /// Al llegar al final de la pantalla no se desplaza: sigue escribiendo
    /// en la última fila.
    NoScroll,
    /// El fotograma dice siempre que su primera fila es la línea 0.
    WrongLineNumbers,
    /// El fotograma dice que su primera fila es la primera línea conservada,
    /// como si no hubiera historial por encima.
    TopLineStuck,
    /// La última línea cuenta dos veces las que hay en el historial, en el
    /// fotograma y en `line_bounds()`.
    LastLineCountsHistoryTwice,
    /// `line_bounds()` no se mueve cuando la pantalla se desplaza.
    StaleLineBounds,
    /// Cuando el historial suelta su línea más antigua, renumera las que
    /// quedan, en el fotograma y en `line_bounds()`. El backend con este
    /// fallo conserva solo [`SHORT_HISTORY`] líneas de historial, para que
    /// se vea con las ocho líneas que escribe la comprobación.
    HistoryRenumbers,
    /// Un fotograma parcial solo trae lo que cambió en el último `feed`.
    PartialOnlyLastFeed,
    /// El `SinceLast` que sigue a un `Full` no trae ninguna fila.
    EmptyPartialAfterFull,
    /// Los fotogramas parciales dicen tener una columna menos de las que
    /// hay.
    PartialOfAnotherWidth,
    /// Tras un cambio de tamaño, `SinceLast` da un fotograma parcial.
    PartialAfterResize,
    /// `resize` fuerza un fotograma completo, pero no cambia el tamaño.
    ResizeKeepsSize,
    /// `resize` borra la pantalla.
    ResizeClearsScreen,
    /// `line_bounds()` sigue contando las filas con las que se creó el
    /// backend, aunque un `resize` las cambie.
    StaleLineBoundsAfterResize,
    /// `resize` lleva el cursor arriba a la izquierda.
    ResizeHomesCursor,
    /// Un fotograma parcial se deja fuera la última fila que cambió.
    PartialForgetsRow,
    /// Las filas que añade un `resize` no salen nunca en un fotograma
    /// parcial.
    NewRowsNotTracked,
    /// Tras un `resize` que encoge, `SinceLast` da un fotograma parcial.
    PartialAfterShrink,
    /// Tras un `resize` que encoge, el fotograma sale de recortar las filas
    /// del fotograma anterior: le falta lo alimentado desde entonces.
    ShrinkKeepsStaleRows,
    /// `line_bounds()` cuenta el mayor número de filas que ha tenido el
    /// backend: no baja cuando un `resize` encoge.
    LineBoundsIgnoreShrink,
    /// Si llega un `feed` entre un `resize` y el fotograma siguiente, ese
    /// fotograma sale parcial.
    PartialAfterResizeAndFeed,
    /// El fotograma completo que sigue a un `resize` que encoge, si antes se
    /// había pedido alguno, trae las filas tal como quedaron al cambiar el
    /// tamaño: le falta lo alimentado después.
    ResizeFrameMissesLaterFeed,
    /// Decide si toca un fotograma completo comparando su tamaño con el del
    /// fotograma anterior: tras dos `resize` que vuelven al tamaño inicial
    /// da uno parcial, que puede serlo, pero sin las filas que se borraron
    /// al encoger.
    PartialAfterRoundTrip,
    /// Un `resize` que no cambia el tamaño da por entregadas las filas que
    /// cambiaron desde el último fotograma.
    SameSizeResizeDropsChanges,

    // --- Fallos que caen en un guion, en el orden de los guiones.

    /// El cursor del fotograma solo se actualiza cuando el fotograma trae
    /// alguna fila.
    CursorNeedsChangedRow,
    /// `drain_events` da por entregadas las filas que cambiaron desde el
    /// último fotograma.
    DrainDropsChanges,
    /// `line_bounds`, llamado después del último `feed`, hace que el
    /// fotograma siguiente dé por entregadas las filas que cambiaron.
    LineBoundsDropsChanges,
    /// `scrollback_text`, llamado después del último `feed`, hace que el
    /// fotograma siguiente dé por entregadas las filas que cambiaron.
    ScrollbackTextDropsChanges,
    /// `encode_input` da por entregadas las filas que cambiaron desde el
    /// último fotograma.
    EncodeDropsChanges,
    /// Borrar parte de una fila (`CSI K` y `CSI J`) no la marca como
    /// cambiada.
    EraseNotRefreshed,
    /// Al desplazarse la pantalla solo se marca como cambiada la última
    /// fila.
    ScrollMarksOnlyLastRow,
    /// La fila que el ajuste automático deja marcada como ajustada no
    /// cuenta como cambiada.
    WrapFlagNotRefreshed,
    /// Pedir un fotograma olvida la secuencia de escape que quedó a medias
    /// al acabar el `feed` anterior.
    SnapshotResetsParser,
    /// Pedir un fotograma olvida los bytes del carácter que quedó a medias
    /// al acabar el `feed` anterior.
    SnapshotDropsPendingUtf8,
    /// Al acabar un `feed` solo guarda dos bytes de un carácter a medias: el
    /// de cuatro bytes cortado tras el tercero se pierde.
    Utf8KeepsTwoBytes,
    /// La fila en la que un carácter ancho no cupo, y que se queda con el
    /// hueco y marcada como ajustada, no cuenta como cambiada.
    SpacerHeadNotRefreshed,
    /// El título del fotograma solo se actualiza cuando el fotograma trae
    /// alguna fila.
    TitleNeedsChangedRow,
    /// Los modos del fotograma solo se actualizan cuando el fotograma trae
    /// alguna fila.
    ModesNeedChangedRow,
    /// Pasar a la pantalla alternativa, o volver de ella, no marca ninguna
    /// fila como cambiada.
    AltScreenSwitchNotRefreshed,
    /// Cada `feed` empieza con el estilo por defecto: olvida el `CSI m` de
    /// los anteriores.
    FeedResetsStyle,
    /// Escribir el mismo carácter con otro estilo no marca su fila como
    /// cambiada.
    StyleNotRefreshed,
    /// Contestar a una consulta de posición del cursor da por entregadas las
    /// filas que cambiaron desde el último fotograma.
    QueryDropsChanges,
    /// Un carácter que se pega a la celda anterior no marca su fila como
    /// cambiada: si la fila ya se había leído, el fotograma siguiente no lo
    /// trae. Es el fallo del «fotograma atrasado» que la nota 0004 midió en
    /// libghostty.
    CombiningNotRefreshed,
    /// El mismo fallo, con una red mal hecha: si al pedir el fotograma el
    /// modo 2027 está apagado, sale completo. No ve el carácter que llegó
    /// con el modo apagado en un `feed` que lo volvió a encender.
    CombiningNetChecksModeAtSnapshot,
    /// El mismo fallo, con otra red mal hecha: al pedir el fotograma se da
    /// por cambiada la fila del cursor. No ve el carácter que llegó en un
    /// `feed` que después bajó de fila.
    CombiningNetOnlyCursorRow,

    // --- Fallos contra la regla de la retención de la salida sincronizada,
    // --- en el orden de sus comprobaciones.

    /// No retiene nunca: `ESC [ ? 2026 h` solo pone el modo.
    SyncHoldIgnored,
    /// Durante la retención dice `sync_held`, pero entrega las filas nuevas.
    HeldFrameBringsRows,
    /// Durante la retención, el cursor del fotograma es el de ese momento.
    HeldCursorMoves,
    /// Durante la retención, el cursor del fotograma está donde estaba en
    /// el último entregado, pero se ve o no según lo de ese momento.
    HeldCursorVisibilityLive,
    /// Durante la retención, los modos del fotograma son los del último
    /// fotograma entregado, sin el 2026.
    HeldModesFrozen,
    /// Durante la retención, `snapshot(Full)` trae las filas de ese momento.
    HeldFullIsLive,
    /// Las respuestas que llegan durante la retención salen cuando se
    /// cierra, como si se guardaran los bytes.
    HoldDelaysReplies,
    /// Durante la retención, si ya se entregó algún fotograma, la posición
    /// del cursor se contesta con la del último, no con la del momento.
    HeldReplyUsesFrameCursor,
    /// `ESC [ ? 2026 l` no cierra la retención: dura hasta su plazo.
    CloseKeepsHolding,
    /// Lo que cambió durante la retención se da por entregado: al cerrarse
    /// no sale.
    CloseLosesHeldRows,
    /// Un `snapshot(Full)` durante la retención da por entregado lo que
    /// cambió en ella: al cerrarse no sale.
    FullDuringHoldMarksDelivered,
    /// `ESC [ ? 2026 l` no cierra la retención que se abrió en el mismo
    /// `feed`: dura hasta su plazo.
    SameFeedCloseIgnored,
    /// Si un `feed` cierra una retención, al acabar el `feed` no queda
    /// ninguna, aunque después abriera otra.
    CloseWinsInFeed,
    /// Solo la primera retención de un backend retiene.
    HoldsOnlyOnce,
    /// Lo que repite un fotograma retenido, fuera de las filas, es lo del
    /// último fotograma completo, no lo del último entregado.
    ShownOnlyOnFullFrames,
    /// Con una retención abierta, el primer fotograma de un backend sale
    /// vacío, como un terminal recién creado.
    HeldFirstFrameBlank,
    /// Una retención abierta antes del primer fotograma no retiene nada:
    /// como no había uno que repetir, los fotogramas siguen al día, con
    /// `sync_held`.
    HoldBeforeFirstFrameIsLive,
    /// Un `resize` al mismo tamaño cierra la retención.
    SameSizeResizeCloses,
    /// Un `resize` que cambia el tamaño no cierra la retención.
    ResizeKeepsHold,
    /// Solo abre una retención si el modo 2026 estaba quitado: un
    /// `ESC [ ? 2026 h` con el modo ya puesto, como queda tras un `resize` o
    /// tras vencer, no abre nada.
    OpensOnlyOnModeChange,

    // --- Fallos contra la regla de `tick`, en el orden de sus
    // --- comprobaciones.

    /// Sin retención, `next_deadline` da la última hora más el plazo.
    DeadlineWithoutHold,
    /// La retención cuenta desde la primera hora que recibió `tick`, no
    /// desde la última.
    DeadlineFromFirstTick,
    /// Cada `tick` con la retención abierta la vuelve a empezar.
    DeadlineRestartsOnTick,
    /// Cualquier `tick` con la retención abierta la vence, llegue o no al
    /// plazo.
    ExpiresOnAnyTick,
    /// La retención vence 1 ms antes de su plazo.
    ExpiresOneMsEarly,
    /// Sin retención, una hora anterior a la última hace retroceder el
    /// reloj.
    EarlierTickMovesClock,
    /// Con la retención abierta, una hora anterior a la última hace que los
    /// fotogramas dejen de respetarla, aunque `next_deadline` siga dando su
    /// plazo.
    EarlierTickReleasesFrames,
    /// Con la retención abierta, `tick` no hace nada: no vence nunca.
    NeverExpires,
    /// El fotograma dice que hay retención mientras el modo 2026 está
    /// puesto, aunque haya vencido.
    ExpiryKeepsFrameHeld,
    /// Al vencer la retención quita el modo 2026.
    ExpiryResetsMode,
    /// Tras vencer, el `feed` siguiente vuelve a retener porque el modo
    /// sigue puesto.
    HoldResumesAfterExpiry,
    /// Tras vencer una retención no abre ninguna más.
    ExpiredForever,
    /// Tras vencer una retención, los fotogramas no respetan las
    /// siguientes, aunque `next_deadline` dé su plazo.
    ExpiryIgnoresLaterHolds,
    /// Otro `ESC [ ? 2026 h` con la retención abierta la vuelve a empezar.
    ReopenExtendsHold,
    /// Sin haber recibido ningún `tick`, retiene sin plazo.
    HoldsWithoutTick,
    /// Al cerrarse la retención, `next_deadline` sigue dando su plazo.
    CloseKeepsDeadline,
    /// Tras un `resize` que cambia el tamaño, `next_deadline` sigue dando el
    /// plazo de la retención que se cerró.
    ResizeKeepsDeadline,

    // --- Fallos contra la regla de las consultas de color, en el orden de
    // --- sus comprobaciones.

    /// `set_default_colors` no hace nada, aunque diga que sí.
    IgnoresDefaultColors,
    /// La respuesta a una consulta de color sale en el `feed` siguiente. Las
    /// demás, no.
    LateColorReply,
    /// Contesta a las consultas de color con 8 bits por canal.
    ColorReplyEightBits,
    /// No contesta a la consulta del color del cursor (`OSC 12`).
    NoCursorColorReply,
    /// Las respuestas de color acaban siempre en BEL, también las de las
    /// consultas que acaban en `ESC \`.
    ColorReplyAlwaysBel,
    /// Contesta a `OSC 4` con una paleta de serie, no con la que se le dio.
    AnswersBuiltInPalette,
    /// Contesta a `OSC 4` con el color del índice siguiente.
    PaletteOffByOne,
    /// De la paleta que se le da solo toma los 16 colores de ANSI: los otros
    /// 240 los pone de serie.
    OnlyAnsiColors,
    /// Contesta dos veces a la consulta del último índice de la paleta.
    RepeatsLastPaletteReply,
    /// Las respuestas de la paleta acaban siempre en BEL. Las del texto, el
    /// fondo y el cursor, no.
    PaletteReplyAlwaysBel,
    /// El fotograma lleva resuelto el color del texto, así que cambia al
    /// cambiar los colores.
    SetColorsChangesFrame,
    /// Cambiar los colores en marcha deja en `replies`, en el `feed`
    /// siguiente, el aviso de cambio de tema, si el programa lo pidió con el
    /// modo 2031.
    SetColorsWritesNotice,
    /// Se queda con los primeros colores que se le dan.
    KeepsFirstColors,
    /// Cambiar los colores en marcha no cambia los 24 grises del final de la
    /// paleta.
    LaterColorsKeepGrays,
    /// Cambiar los colores en marcha da por entregadas las filas que
    /// cambiaron desde el último fotograma.
    SetColorsDropsChanges,
    /// Si un `feed` acaba en mitad de una consulta de color, detrás del `?`,
    /// contesta sin esperar al final.
    AnswersUnfinishedQuery,
    /// Una consulta de color que acaba en `ESC \`, con el `ESC` en un `feed`
    /// y la barra en otro, se pierde.
    SplitTerminatorLosesQuery,
    /// Cambiar los colores en marcha pierde la secuencia de escape que quedó
    /// a medias al acabar el `feed` anterior.
    SetColorsDropsSplitQuery,
    /// No entiende los colores escritos como `#rrggbb`.
    IgnoresHashColors,
    /// No entiende los colores escritos como `rgb:rr/gg/bb`.
    IgnoresSlashColors,
    /// No hace caso de los cambios de color que acaban en `ESC \`.
    IgnoresColorsEndingInSt,
    /// De la paleta, el programa solo puede cambiar los 16 colores de ANSI.
    ProgramChangesOnlyAnsi,
    /// Cuando el programa cambia un color, contesta con él, como si lo
    /// hubiera preguntado.
    RepliesToColorChange,
    /// Al recibir otros colores, borra los que cambió el programa.
    SetColorsDropsProgramColors,
    /// Si el programa ha cambiado algún índice, la paleta nueva no llega a los
    /// demás.
    ProgramPaletteBlocksDefaults,
    /// Si el programa pone el mismo valor que ya es el de por defecto, no lo
    /// cuenta como un cambio: se va con los colores siguientes.
    SameColorIsNotAChange,
    /// Un reinicio de color contesta con el color que queda, como si se
    /// hubiera preguntado.
    RepliesToColorReset,
    /// No hace caso de los reinicios de color que acaban en `ESC \`.
    IgnoresResetsEndingInSt,
    /// `OSC 104 ; n` reinicia la paleta entera.
    ResetOneColorResetsAll,
    /// Los reinicios (`OSC 104`, `110`, `111` y `112`) vuelven a los primeros
    /// colores que se le dieron, no a los últimos.
    ResetsToFirstColors,
    /// `OSC 104 ; a ; b` solo reinicia el primero.
    ResetListOnlyFirst,
    /// `OSC 104` sin índices no hace nada.
    PaletteResetIgnored,
    /// `OSC 104` sin índices solo reinicia los 16 colores de ANSI.
    PaletteResetOnlyAnsi,
    /// `OSC 110`, `111` y `112` no hacen nada.
    DynamicResetsIgnored,
    /// `OSC 110`, `111` y `112` reinician, cada uno, el texto, el fondo y el
    /// cursor.
    DynamicResetRestoresAll,
    /// `OSC 110`, `111` y `112` reinician, además, la paleta entera.
    DynamicResetsClearPalette,
    /// `OSC 111` reinicia el fondo y también el texto.
    BackgroundResetRestoresText,
    /// `OSC 112` reinicia el cursor, el texto y el fondo.
    CursorResetRestoresAll,
    /// `OSC 112` no hace nada.
    CursorResetIgnored,
    /// Un cambio de color partido en dos `feed` se pierde.
    SplitColorChangeLost,
    /// Un reinicio de color partido en dos `feed` se pierde.
    SplitColorResetLost,
    /// Contesta a las consultas de color al acabar el `feed`, con el color
    /// que haya entonces.
    ColorReplyAtEndOfFeed,
    /// Las respuestas de color, cada una con el color de su momento, salen
    /// detrás de todas las demás del mismo `feed`.
    ColorRepliesAfterOthers,
    /// `ESC c` contesta con los atributos del dispositivo, como si se
    /// hubieran preguntado.
    RepliesToFullReset,
    /// `ESC c` devuelve la paleta, pero conserva el texto, el fondo y el
    /// cursor que puso el programa. Es lo que hace libghostty (nota 0007,
    /// M5).
    FullResetKeepsProgramColors,
    /// `ESC c` devuelve el texto, el fondo y el cursor, pero conserva la
    /// paleta que puso el programa.
    FullResetKeepsPalette,
    /// `ESC c` devuelve el texto, el fondo, el cursor y los 16 colores de
    /// ANSI, pero conserva los otros 240 que puso el programa.
    FullResetOnlyAnsi,
    /// `ESC c` partido en dos `feed` no reinicia los colores.
    SplitFullResetKeepsColors,
    /// `ESC c` vuelve a los primeros colores que se le dieron, no a los
    /// últimos.
    FullResetToFirstColors,
    /// El reinicio de colores de `ESC c` se hace al acabar el `feed`: se
    /// lleva lo que el programa cambió detrás.
    FullResetAtEndOfFeed,
    /// Las consultas que llegan detrás de `ESC c` en el mismo `feed` se
    /// contestan todavía con los colores que había puesto el programa.
    QueryAfterFullResetSeesOldColors,
    /// Un `resize` que cambia el tamaño olvida los colores que se le dieron.
    ResizeForgetsDefaultColors,
    /// Un `resize` que encoge olvida los que cambió el programa.
    ResizeForgetsProgramColors,
    /// Tras un `resize` que cambia el tamaño, los reinicios de color no hacen
    /// nada.
    NoColorResetAfterResize,

    // --- Fallos contra la regla de moverse por el historial, en el orden de
    // --- sus comprobaciones.
    /// `scroll` no hace nada.
    ScrollIgnored,
    /// No llega a la línea más antigua: se queda en la siguiente.
    ScrollStopsBeforeTheOldest,
    /// Moverse hacia abajo no llega a la pantalla: se queda en la última
    /// línea del historial.
    ScrollNeverReachesTheScreen,
    /// Moverse cambia un parcial en el número de la línea de arriba, y no
    /// trae las filas.
    ScrollBringsNoRows,
    /// Las filas del historial salen sin su estilo.
    HistoryWithoutStyle,
    /// El cursor se sigue viendo aunque su fila no se vea.
    CursorSeenAwayFromItsLine,
    /// `line_bounds()` acaba en la última línea que se ve.
    LineBoundsFollowTheView,
    /// `scrollback_text` no da las líneas de la pantalla que no se ven.
    ScrollbackTextFollowsTheView,
    /// La posición del cursor que se contesta es la de lo que se ve.
    ReplyFollowsTheView,
    /// Moverse toca la campana.
    ScrollRingsTheBell,
    /// El cursor sale en la fila que ocupa en la pantalla, no en la de lo que
    /// se ve.
    CursorIgnoresTheView,
    /// Lo que cambia el programa se busca en la fila de la pantalla, no en la
    /// de lo que se ve.
    ChangesIgnoreTheView,
    /// Cualquier salida devuelve a la pantalla.
    OutputReturnsToTheScreen,
    /// Se guarda a qué distancia de la pantalla se está y no qué línea se ve:
    /// lo que se lee se mueve con cada línea nueva.
    OutputMovesTheView,
    /// Cuando el historial suelta la línea de arriba, se vuelve a la
    /// pantalla.
    EvictionReturnsToTheScreen,
    /// Al borrar el historial se sigue quieto en la línea más antigua, y lo
    /// que llega después no se ve.
    ClearedHistoryKeepsTheView,
    /// Un cambio de tamaño devuelve a la pantalla.
    ResizeReturnsToTheScreen,
    /// La pantalla alternativa se ve movida, con el historial de la principal
    /// encima.
    AltScreenShowsHistory,
    /// Entrar en la pantalla alternativa olvida dónde se estaba.
    AltScreenForgetsTheView,
    /// Pedir la pantalla desde la alternativa no hace nada.
    BottomIgnoredInAltScreen,
    /// Moverse durante una retención se ve en el acto.
    ScrollBreaksTheHold,
    /// Moverse durante una retención no hace nada.
    ScrollLostDuringTheHold,
    /// Cerrar una retención devuelve a la pantalla.
    CloseReturnsToTheScreen,

    // --- Fallos contra «el texto entre dos celdas es lo que hay escrito entre
    // --- ellas», en el orden de sus comprobaciones.
    /// `text` no da nada si la segunda celda va antes que la primera.
    TextNeedsTheOrder,
    /// La última celda no entra.
    TextWithoutTheLastCell,
    /// De la segunda mitad de un carácter ancho no sale el carácter.
    TextSplitsWideChars,
    /// Si se acaba en el hueco del final de una fila, sale también el carácter
    /// ancho que no cupo en él, que está en la siguiente. Es lo que hace el
    /// formateador de libghostty.
    TextTakesTheNextWideChar,
    /// Una línea partida sale con un salto donde se partió.
    TextBreaksWrappedLines,
    /// Si una de las dos celdas no se conserva o no existe, no sale nada.
    TextNeedsBothCells,
    /// No salen las líneas de la pantalla que no se ven.
    TextFollowsTheView,
    /// `text`, llamado después del último `feed`, hace que el fotograma
    /// siguiente dé por entregadas las filas que cambiaron.
    TextDropsChanges,
    /// En la pantalla alternativa sale lo que hay en la principal.
    TextReadsTheMainScreen,
}

impl Flaw {
    /// Líneas de historial que conserva el backend que lleva este fallo.
    fn history(self) -> usize {
        match self {
            Self::HistoryRenumbers | Self::EvictionReturnsToTheScreen => SHORT_HISTORY,
            _ => DEFAULT_HISTORY,
        }
    }
}

/// Una celda del terminal de juguete.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ToyCell {
    ch: char,
    /// Los puntos de código que se pegaron detrás de `ch`.
    extra: String,
    width: CellWidth,
    fg: Color,
    attrs: CellAttrs,
}

impl ToyCell {
    fn blank() -> Self {
        Self {
            ch: ' ',
            extra: String::new(),
            width: CellWidth::Narrow,
            fg: Color::Default,
            attrs: CellAttrs::NONE,
        }
    }
}

/// Una fila de la pantalla o del historial.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Line {
    cells: Vec<ToyCell>,
    wrapped: bool,
}

impl Line {
    fn blank(cols: usize) -> Self {
        Self {
            cells: vec![ToyCell::blank(); cols],
            wrapped: false,
        }
    }

    /// El texto de la fila, sin los espacios del final.
    fn text(&self) -> String {
        Self::text_of(&self.cells).trim_end_matches(' ').to_owned()
    }

    /// El texto de unas celdas seguidas. De un carácter ancho cuenta la primera.
    fn text_of(cells: &[ToyCell]) -> String {
        let mut text = String::new();
        for cell in cells {
            if matches!(cell.width, CellWidth::Narrow | CellWidth::Wide) {
                text.push(cell.ch);
                text.push_str(&cell.extra);
            }
        }
        text
    }

    /// Deja la fila sin mitades sueltas de un carácter ancho.
    fn sanitize(&mut self) {
        for x in 0..self.cells.len() {
            let orphan = match self.cells[x].width {
                CellWidth::Wide => self
                    .cells
                    .get(x + 1)
                    .is_none_or(|next| next.width != CellWidth::SpacerTail),
                CellWidth::SpacerTail => x == 0 || self.cells[x - 1].width != CellWidth::Wide,
                CellWidth::Narrow | CellWidth::SpacerHead => false,
            };
            if orphan {
                self.cells[x] = ToyCell::blank();
            }
        }
    }
}

/// Lo que se pinta del último fotograma entregado, fuera de las filas: lo
/// que da un fotograma mientras dura una retención.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Shown {
    cursor: Cursor,
    title: String,
    top_line: u64,
    lines: LineBounds,
    /// Solo lo usa el fallo que congela también los modos.
    modes: Modes,
}

impl Shown {
    /// Lo de un terminal recién creado de ese tamaño.
    fn blank(size: GridSize) -> Self {
        let frame = Frame::blank(size);
        Self {
            cursor: frame.cursor,
            title: frame.title,
            top_line: frame.top_line,
            lines: frame.lines,
            modes: frame.modes,
        }
    }
}

/// Uno de los colores por los que puede preguntar un programa.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ColorSlot {
    Foreground,
    Background,
    Cursor,
    Palette(u8),
}

impl ColorSlot {
    /// Los que cambian `OSC 10`, `11` y `12`.
    const DYNAMIC: [Self; 3] = [Self::Foreground, Self::Background, Self::Cursor];

    /// El que le toca de `colors`.
    fn of(self, colors: &TerminalColors) -> Rgb {
        match self {
            Self::Foreground => colors.foreground,
            Self::Background => colors.background,
            Self::Cursor => colors.cursor,
            Self::Palette(index) => colors.palette[index],
        }
    }
}

/// Los colores que cambió el programa: `None`, los que no.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ProgramColors {
    foreground: Option<Rgb>,
    background: Option<Rgb>,
    cursor: Option<Rgb>,
    palette: [Option<Rgb>; Palette::LEN],
}

impl ProgramColors {
    const NONE: Self = Self {
        foreground: None,
        background: None,
        cursor: None,
        palette: [None; Palette::LEN],
    };

    fn slot(&mut self, slot: ColorSlot) -> &mut Option<Rgb> {
        match slot {
            ColorSlot::Foreground => &mut self.foreground,
            ColorSlot::Background => &mut self.background,
            ColorSlot::Cursor => &mut self.cursor,
            ColorSlot::Palette(index) => &mut self.palette[usize::from(index)],
        }
    }
}

/// En qué punto de una secuencia de escape está el intérprete.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Parser {
    Ground,
    Escape,
    Csi(Vec<u8>),
    Osc(Vec<u8>),
    /// Dentro de un OSC, justo después de un ESC.
    OscEscape(Vec<u8>),
}

/// El backend de juguete.
pub(crate) struct ToyBackend {
    size: GridSize,
    flaw: Option<Flaw>,
    history_cap: usize,

    main: Vec<Line>,
    alt: Vec<Line>,
    alt_active: bool,
    /// Las líneas que salieron por arriba de la pantalla principal.
    history: VecDeque<Line>,
    /// Cuántas líneas ha perdido ya el historial. Es el número de la primera
    /// línea conservada.
    evicted: u64,
    /// La línea que se ve arriba, si se está en el historial. `None` si se ve
    /// la pantalla.
    view: Option<u64>,

    x: usize,
    y: usize,
    /// El cursor está en la última columna y el siguiente carácter baja de
    /// fila.
    pending_wrap: bool,
    saved_cursor: (usize, usize),
    cursor_visible: bool,
    fg: Color,
    attrs: CellAttrs,
    modes: Modes,
    title: String,
    scheme: ColorScheme,
    /// Los colores por defecto, si se le han dado con `set_default_colors`.
    /// Hasta entonces no contesta a las consultas de color.
    colors: Option<TerminalColors>,
    /// Los que cambió el programa, que van por encima.
    program_colors: ProgramColors,
    /// La retención del modo 2026 y su plazo.
    sync: SyncHold,
    /// Qué formatos de teclado deja la regla de entrada.
    input: InputConfig,
    /// Lo que se pintó en el último fotograma, fuera de las filas, que son
    /// las de `cache`.
    shown_frame: Option<Shown>,

    parser: Parser,
    utf8: Vec<u8>,
    events: Vec<TermEvent>,
    /// Las respuestas del `feed` en curso.
    out: Vec<u8>,
    /// Lo que un fallo dejó para el `feed` siguiente: una respuesta
    /// retrasada o repetida, o un aviso de tamaño.
    late: Vec<u8>,
    /// La última respuesta que salió, para el fallo que la repite tras
    /// `drain_events`.
    last_reply: Vec<u8>,
    /// Consultas de posición sin contestar, para el fallo que las contesta
    /// al acabar el `feed`.
    pending_queries: usize,

    /// Las filas tal como salieron en el último fotograma.
    cache: Vec<FrameRow>,
    /// Las filas que cambiaron desde el último fotograma.
    dirty: Vec<bool>,
    /// El siguiente fotograma sale completo aunque se pida `SinceLast`.
    force_full: bool,

    /// Las filas con las que se creó, para el fallo que no sigue a las que
    /// añade un `resize`.
    initial_rows: u16,
    /// Cuántos fotogramas se han pedido.
    snapshots: u32,
    /// El último fotograma se pidió con `Full`.
    after_full: bool,
    /// Dónde estaba el cursor cuando se pidió el último fotograma.
    frame_cursor: Option<(usize, usize)>,
    /// Ha habido un `resize` que cambió el tamaño.
    resized: bool,

    // Lo que sigue solo lo usan los fallos.
    /// El mayor número de filas que ha tenido, para el fallo en el que
    /// `line_bounds()` no encoge.
    most_rows: u16,
    /// Una respuesta retrasada: pasa a `late` al acabar el `feed` en curso,
    /// y sale en el siguiente.
    deferred: Vec<u8>,
    /// La próxima respuesta se descarta, para el fallo que la toma por un
    /// aviso de tamaño.
    swallow_next: bool,
    /// El cursor, los modos y el título del último fotograma que trajo
    /// alguna fila, para los fallos que solo los actualizan entonces.
    shown: Option<(Cursor, Modes, String)>,
    /// El tamaño del último fotograma, para el fallo que decide si toca uno
    /// completo comparando tamaños.
    frame_size: Option<GridSize>,
    /// Hubo un `resize` y todavía no se ha pedido su fotograma, para el
    /// fallo que lo olvida si llega un `feed` antes.
    resize_pending: bool,
    /// Las filas tal como quedaron al cambiar el tamaño, para el fallo que
    /// las entrega sin lo alimentado después.
    resize_rows: Option<Vec<FrameRow>>,
    /// Se llamó a `line_bounds` o a `scrollback_text` después del último
    /// `feed`, para los fallos en los que esa lectura se lleva las filas
    /// cambiadas. Va en una celda de `std` porque los dos reciben `&self`.
    read_since_feed: std::cell::Cell<bool>,
    /// Si escribe el aviso de tamaño al encender el modo 2048, el tamaño de
    /// celda con el que lo escribe.
    report_on_enable: Option<CellPixels>,
    /// La última hora que recibió `tick`, para los fallos del plazo.
    last_tick: Option<Instant>,
    /// Cuántas retenciones se han abierto.
    holds_opened: u32,
    /// El `feed` en curso cerró una retención.
    closed_in_feed: bool,
    /// Alguna retención ha vencido.
    expired_once: bool,
    /// Una retención abierta sin haber recibido ningún `tick`, para el
    /// fallo que la respeta sin plazo.
    untimed_hold: bool,
    /// El plazo de la última retención que se cerró, para el fallo que lo
    /// sigue dando.
    stale_deadline: Option<Instant>,
    /// Las respuestas que un fallo guarda mientras dura la retención.
    held_replies: Vec<u8>,
    /// El `feed` en curso abrió la retención que hay abierta.
    opened_in_feed: bool,
    /// La retención abierta se abrió antes del primer fotograma.
    opened_before_first_frame: bool,
    /// Un fallo dejó de respetar la retención abierta en los fotogramas.
    released: bool,
    /// Los primeros colores que se le dieron, para los fallos que vuelven a
    /// ellos.
    first_colors: Option<TerminalColors>,
    /// Consultas de color sin contestar, para el fallo que las contesta al
    /// acabar el `feed`.
    pending_colors: Vec<(ColorSlot, &'static [u8])>,
    /// Las respuestas de color, para el fallo que las deja detrás de las
    /// demás.
    color_replies: Vec<u8>,
    /// La secuencia de escape en curso empezó en un `feed` anterior.
    sequence_was_split: bool,
    /// Un fallo dejó el reinicio de colores de `ESC c` para el final del
    /// `feed`.
    reset_at_end: bool,
    /// Los colores del programa que quitó el `ESC c` del `feed` en curso,
    /// para el fallo que sigue contestando con ellos.
    before_reset: Option<ProgramColors>,
}

impl ToyBackend {
    /// Un backend de juguete que cumple el contrato.
    pub(crate) fn new(size: GridSize) -> Self {
        Self::build(size, None, DEFAULT_HISTORY)
    }

    /// Uno que lo incumple de la manera que dice `flaw`.
    pub(crate) fn with_flaw(size: GridSize, flaw: Flaw) -> Self {
        Self::build(size, Some(flaw), flaw.history())
    }

    /// Uno que cumple el contrato y conserva `lines` líneas de historial.
    pub(crate) fn with_history(size: GridSize, lines: usize) -> Self {
        Self::build(size, None, lines)
    }

    /// Uno que lo incumple de la manera que dice `flaw` y conserva `lines`
    /// líneas de historial.
    pub(crate) fn with_flaw_and_history(size: GridSize, flaw: Flaw, lines: usize) -> Self {
        Self::build(size, Some(flaw), lines)
    }

    /// Uno que cumple el contrato y que, como libghostty, escribe el aviso
    /// de tamaño en el `feed` que enciende el modo 2048: con celdas de
    /// `cell_px` píxeles hasta el primer `resize`, y con las del último
    /// `resize` después.
    pub(crate) fn with_size_report_on_enable(size: GridSize, cell_px: CellPixels) -> Self {
        let mut backend = Self::build(size, None, DEFAULT_HISTORY);
        backend.report_on_enable = Some(cell_px);
        backend
    }

    /// Uno que cumple el contrato y aplica la regla de entrada con `input`.
    /// Los demás, con [`InputConfig::ALL`].
    pub(crate) fn with_input_config(size: GridSize, input: InputConfig) -> Self {
        let mut backend = Self::build(size, None, DEFAULT_HISTORY);
        backend.input = input;
        backend
    }

    fn build(size: GridSize, flaw: Option<Flaw>, history_cap: usize) -> Self {
        let cols = usize::from(size.cols());
        let rows = usize::from(size.rows());
        let mut backend = Self {
            size,
            flaw,
            history_cap,
            main: vec![Line::blank(cols); rows],
            alt: vec![Line::blank(cols); rows],
            alt_active: false,
            history: VecDeque::new(),
            evicted: 0,
            view: None,
            x: 0,
            y: 0,
            pending_wrap: false,
            saved_cursor: (0, 0),
            cursor_visible: true,
            fg: Color::Default,
            attrs: CellAttrs::NONE,
            modes: Modes::default(),
            title: String::new(),
            scheme: ColorScheme::Dark,
            colors: None,
            program_colors: ProgramColors::NONE,
            sync: SyncHold::new(),
            input: InputConfig::ALL,
            shown_frame: None,
            parser: Parser::Ground,
            utf8: Vec::new(),
            events: Vec::new(),
            out: Vec::new(),
            late: Vec::new(),
            last_reply: Vec::new(),
            pending_queries: 0,
            cache: (0..size.rows())
                .map(|y| FrameRow::blank(y, size.cols()))
                .collect(),
            dirty: vec![false; rows],
            force_full: flaw != Some(Flaw::PartialFirst),
            initial_rows: size.rows(),
            snapshots: 0,
            after_full: false,
            frame_cursor: None,
            resized: false,
            most_rows: size.rows(),
            deferred: Vec::new(),
            swallow_next: false,
            shown: None,
            frame_size: None,
            resize_pending: false,
            resize_rows: None,
            read_since_feed: std::cell::Cell::new(false),
            report_on_enable: None,
            last_tick: None,
            holds_opened: 0,
            closed_in_feed: false,
            expired_once: false,
            untimed_hold: false,
            stale_deadline: None,
            held_replies: Vec::new(),
            opened_in_feed: false,
            opened_before_first_frame: false,
            released: false,
            first_colors: None,
            pending_colors: Vec::new(),
            color_replies: Vec::new(),
            sequence_was_split: false,
            reset_at_end: false,
            before_reset: None,
        };
        if backend.has(Flaw::Banner) {
            for (cell, ch) in backend.main[0].cells.iter_mut().zip("juguete".chars()) {
                cell.ch = ch;
            }
            backend.dirty[0] = true;
        }
        backend
    }

    /// El tema que se le dijo con `set_color_scheme`.
    pub(crate) fn color_scheme(&self) -> ColorScheme {
        self.scheme
    }

    fn has(&self, flaw: Flaw) -> bool {
        self.flaw == Some(flaw)
    }

    fn cols(&self) -> usize {
        usize::from(self.size.cols())
    }

    fn rows(&self) -> usize {
        usize::from(self.size.rows())
    }

    fn screen(&mut self) -> &mut Vec<Line> {
        if self.alt_active {
            &mut self.alt
        } else {
            &mut self.main
        }
    }

    /// La línea absoluta de la fila 0 de la pantalla.
    fn top_line(&self) -> u64 {
        self.first_line() + self.history.len() as u64
    }

    /// La línea absoluta de la más antigua que se conserva: tantas como
    /// líneas ha perdido ya el historial.
    fn first_line(&self) -> u64 {
        if self.has(Flaw::HistoryRenumbers) {
            0
        } else {
            self.evicted
        }
    }

    /// La línea de arriba de lo que se ve, si no es la pantalla. En la
    /// alternativa no hay historial que ver.
    fn away(&self) -> Option<u64> {
        let hidden = self.alt_active && !self.has(Flaw::AltScreenShowsHistory);
        self.view.filter(|_| !hidden)
    }

    /// Cuántas filas más abajo de lo que se ve empieza la pantalla.
    fn screen_offset(&self) -> usize {
        self.away().map_or(0, |line| {
            usize::try_from(self.top_line().saturating_sub(line)).unwrap_or(usize::MAX)
        })
    }

    /// La línea de arriba pasa a ser `view`, y todas las filas cambian.
    fn set_view(&mut self, view: Option<u64>) {
        if self.view != view {
            self.view = view;
            if !self.has(Flaw::ScrollBringsNoRows) {
                self.mark_all_dirty();
            }
        }
    }

    /// Borra el historial (`CSI 3 J`).
    fn clear_history(&mut self) {
        self.evicted += self.history.len() as u64;
        self.history.clear();
        if self.has(Flaw::ClearedHistoryKeepsTheView) {
            self.view = self.view.map(|_| self.first_line());
            self.mark_all_dirty();
        } else {
            self.set_view(None);
        }
    }

    /// Primera y última línea que se conservan de verdad.
    fn kept_lines(&self) -> LineBounds {
        LineBounds {
            first: self.first_line(),
            last: self.top_line() + u64::from(self.size.rows() - 1),
        }
    }

    /// La línea `number`, en `screen` o en el historial.
    fn line_at<'a>(&'a self, screen: &'a [Line], number: u64) -> Option<&'a Line> {
        if let Some(row) = number.checked_sub(self.top_line()) {
            return screen.get(usize::try_from(row).ok()?);
        }
        let index = number.checked_sub(self.first_line())?;
        self.history.get(usize::try_from(index).ok()?)
    }

    /// Da por entregadas las filas que cambiaron desde el último fotograma,
    /// sin entregarlas: uno completo las trae, y uno parcial, no. Solo lo
    /// usan los fallos.
    fn drop_changes(&mut self) {
        for y in 0..self.rows() {
            if self.dirty[y] {
                self.cache[y] = self.render_row(y);
            }
        }
        self.dirty.fill(false);
    }

    /// La línea de la fila 0 y las líneas conservadas, tal como las dice el
    /// fotograma.
    fn frame_numbering(&self) -> (u64, LineBounds) {
        let top = self.top_line();
        let kept = self.kept_lines();
        match self.flaw {
            Some(Flaw::WrongLineNumbers) => (
                0,
                LineBounds {
                    first: 0,
                    last: u64::from(self.size.rows() - 1),
                },
            ),
            Some(Flaw::LinesFromOne) => (
                top + 1,
                LineBounds {
                    first: kept.first + 1,
                    last: kept.last + 1,
                },
            ),
            Some(Flaw::LastLineExclusive) => (
                top,
                LineBounds {
                    first: kept.first,
                    last: kept.last + 1,
                },
            ),
            Some(Flaw::TopLineStuck) => (kept.first, kept),
            Some(Flaw::LastLineCountsHistoryTwice) => (
                top,
                LineBounds {
                    first: kept.first,
                    last: kept.last + self.history.len() as u64,
                },
            ),
            _ => (top, kept),
        }
    }

    /// Dónde dice el fotograma que está el cursor. `previous` es dónde
    /// estaba cuando se pidió el fotograma anterior.
    fn frame_cursor(&self, previous: Option<(usize, usize)>) -> (usize, usize) {
        match self.flaw {
            Some(Flaw::StaleCursor) => previous.unwrap_or((0, 0)),
            Some(Flaw::OneBasedCursor) => (self.x + 1, self.y + 1),
            Some(Flaw::CursorRowStuck) => (self.x, 0),
            _ => (self.x, self.y),
        }
    }

    /// Deja en `out` la respuesta a la consulta de posición del cursor.
    fn reply_cursor_position(&mut self) {
        let (x, y) = match self.frame_cursor {
            Some(shown) if self.has(Flaw::ReplyUsesFrameCursor) => shown,
            Some(shown) if self.has(Flaw::HeldReplyUsesFrameCursor) && self.held() => shown,
            _ if self.has(Flaw::AltScreenReplyUsesMainCursor) && self.alt_active => {
                self.saved_cursor
            }
            _ if self.has(Flaw::ReplyFollowsTheView) => (self.x, self.y + self.screen_offset()),
            _ => (self.x, self.y),
        };
        let reply = format!("\x1b[{};{}R", y + 1, x + 1);
        self.out.extend_from_slice(reply.as_bytes());
        if self.has(Flaw::DuplicatesReply) {
            self.out.extend_from_slice(reply.as_bytes());
        }
    }

    /// Deja en `out` la respuesta a la consulta de atributos del
    /// dispositivo.
    fn reply_device_attributes(&mut self) {
        const REPLY: &[u8] = b"\x1b[?62;22c";
        match self.flaw {
            Some(Flaw::NoDeviceAttributes) => {}
            Some(Flaw::NoDeviceAttributesInAltScreen) if self.alt_active => {}
            Some(Flaw::MalformedDeviceAttributes) => {
                self.out.extend_from_slice(b"\x1b[?62;22");
            }
            Some(Flaw::LateDeviceAttributesAfterSnapshot) if self.snapshots > 0 => {
                self.deferred.extend_from_slice(REPLY);
            }
            _ => self.out.extend_from_slice(REPLY),
        }
    }

    fn mark_all_dirty(&mut self) {
        self.dirty.fill(true);
    }

    // --- La retención del modo 2026 ----------------------------------------

    /// El programa abrió una retención con `ESC [ ? 2026 h`.
    fn open_hold(&mut self) {
        match self.flaw {
            Some(Flaw::SyncHoldIgnored) => return,
            Some(Flaw::HoldsOnlyOnce) if self.holds_opened > 0 => return,
            Some(Flaw::ExpiredForever) if self.expired_once => return,
            Some(Flaw::HoldsWithoutTick) if self.last_tick.is_none() => {
                self.untimed_hold = true;
                return;
            }
            Some(Flaw::ReopenExtendsHold) => self.sync.close(),
            _ => {}
        }
        let was_held = self.sync.is_held();
        self.holds_opened += 1;
        self.sync.open();
        if !was_held && self.sync.is_held() {
            self.opened_in_feed = true;
            self.opened_before_first_frame = self.snapshots == 0;
            self.released = false;
        }
    }

    /// El programa cerró la retención con `ESC [ ? 2026 l`.
    fn close_hold(&mut self) {
        if self.has(Flaw::CloseKeepsHolding)
            || (self.has(Flaw::SameFeedCloseIgnored) && self.opened_in_feed)
        {
            return;
        }
        if self.has(Flaw::CloseKeepsDeadline) {
            self.stale_deadline = self.sync.deadline().or(self.stale_deadline);
        }
        self.closed_in_feed = true;
        self.opened_in_feed = false;
        self.untimed_hold = false;
        self.sync.close();
        if self.has(Flaw::CloseReturnsToTheScreen) {
            self.set_view(None);
        }
    }

    /// Hay una retención sin vencer.
    fn held(&self) -> bool {
        if self.has(Flaw::ExpiryKeepsFrameHeld) {
            return self.modes.sync_output;
        }
        if self.released || (self.has(Flaw::ExpiryIgnoresLaterHolds) && self.expired_once) {
            return false;
        }
        self.sync.is_held() || self.untimed_hold
    }

    /// El cursor del fotograma, en `(x, y)`.
    fn cursor_at(&self, (x, y): (usize, usize)) -> Cursor {
        Cursor {
            x: u16::try_from(x).unwrap_or(u16::MAX),
            y: u16::try_from(y).unwrap_or(u16::MAX),
            visible: self.cursor_visible,
            shape: CursorShape::Block,
            blinking: false,
        }
    }

    /// El fotograma mientras dura una retención: lo que se entregó en el
    /// último, sin filas nuevas, con los modos al día y `sync_held`. Las
    /// filas que cambiaron siguen marcadas para cuando acabe.
    fn held_frame(&mut self, kind: SnapshotKind) -> Frame {
        let full = kind == SnapshotKind::Full || self.force_full;
        self.force_full = false;
        self.snapshots += 1;
        if self.has(Flaw::CloseLosesHeldRows)
            || (self.has(Flaw::FullDuringHoldMarksDelivered) && kind == SnapshotKind::Full)
        {
            self.dirty.fill(false);
        }
        let shown = self
            .shown_frame
            .clone()
            .unwrap_or_else(|| Shown::blank(self.size));
        let mut cursor = if self.has(Flaw::HeldCursorMoves) {
            self.cursor_at((self.x, self.y))
        } else {
            shown.cursor
        };
        if self.has(Flaw::HeldCursorVisibilityLive) {
            cursor.visible = self.cursor_visible;
        }
        let modes = if self.has(Flaw::HeldModesFrozen) {
            shown.modes
        } else {
            self.modes
        };
        Frame {
            size: self.size,
            full,
            rows: if full { self.cache.clone() } else { Vec::new() },
            cursor,
            modes,
            sync_held: true,
            title: shown.title,
            top_line: shown.top_line,
            lines: shown.lines,
        }
    }

    // --- Los colores -------------------------------------------------------

    /// El color en vigor: el que puso el programa o, si no, el que se le dio.
    /// `None` si todavía no se le ha dado ninguno.
    fn color_in_effect(&mut self, slot: ColorSlot) -> Option<Rgb> {
        let colors = self.colors.as_ref()?;
        // Sin fallo, `before_reset` está vacío.
        let before = self.before_reset.as_mut();
        let before = before.and_then(|before| *before.slot(slot));
        if let Some(color) = self.program_colors.slot(slot).or(before) {
            return Some(color);
        }
        Some(match (self.flaw, slot) {
            (Some(Flaw::AnswersBuiltInPalette), ColorSlot::Palette(index)) => {
                Palette::xterm([Rgb::default(); 16])[index]
            }
            (Some(Flaw::PaletteOffByOne), ColorSlot::Palette(index)) => {
                colors.palette[index.wrapping_add(1)]
            }
            _ => slot.of(colors),
        })
    }

    /// `OSC 4`, `10`, `11` o `12`, con `?` o con un color. `terminator` es el
    /// final de la secuencia.
    fn color_sequence(&mut self, slot: ColorSlot, value: &str, terminator: &'static [u8]) {
        if value == "?" {
            if self.has(Flaw::ColorReplyAtEndOfFeed) {
                self.pending_colors.push((slot, terminator));
            } else {
                self.reply_color(slot, terminator);
            }
            return;
        }
        let ignored = match self.flaw {
            Some(Flaw::IgnoresHashColors) => value.starts_with('#'),
            Some(Flaw::IgnoresSlashColors) => value.starts_with("rgb:"),
            Some(Flaw::IgnoresColorsEndingInSt) => terminator == ST,
            Some(Flaw::ProgramChangesOnlyAnsi) => matches!(slot, ColorSlot::Palette(16..)),
            Some(Flaw::SplitColorChangeLost) => self.sequence_was_split,
            _ => false,
        };
        if ignored {
            return;
        }
        if let Some(color) = parse_color(value) {
            let given = self.colors.as_ref().map(|colors| slot.of(colors));
            let same = self.has(Flaw::SameColorIsNotAChange) && given == Some(color);
            *self.program_colors.slot(slot) = (!same).then_some(color);
            if self.has(Flaw::RepliesToColorChange) {
                self.reply_color(slot, terminator);
            }
        }
    }

    /// Deja en `out` la respuesta a una consulta de color.
    fn reply_color(&mut self, slot: ColorSlot, terminator: &'static [u8]) {
        if self.has(Flaw::NoCursorColorReply) && slot == ColorSlot::Cursor {
            return;
        }
        let Some(Rgb { r, g, b }) = self.color_in_effect(slot) else {
            return;
        };
        let code = match slot {
            ColorSlot::Foreground => "10".to_owned(),
            ColorSlot::Background => "11".to_owned(),
            ColorSlot::Cursor => "12".to_owned(),
            ColorSlot::Palette(index) => format!("4;{index}"),
        };
        let color = if self.has(Flaw::ColorReplyEightBits) {
            format!("rgb:{r:02x}/{g:02x}/{b:02x}")
        } else {
            // 257 repite el byte: 0xab da 0xabab.
            let [r, g, b] = [r, g, b].map(|channel| u16::from(channel) * 257);
            format!("rgb:{r:04x}/{g:04x}/{b:04x}")
        };
        let always_bel = self.has(Flaw::ColorReplyAlwaysBel)
            || (self.has(Flaw::PaletteReplyAlwaysBel) && matches!(slot, ColorSlot::Palette(_)));
        let terminator = if always_bel { BEL } else { terminator };
        let reply = [
            b"\x1b]",
            code.as_bytes(),
            b";",
            color.as_bytes(),
            terminator,
        ]
        .concat();
        let replies = match self.flaw {
            Some(Flaw::LateColorReply) => &mut self.deferred,
            Some(Flaw::ColorRepliesAfterOthers) => &mut self.color_replies,
            _ => &mut self.out,
        };
        replies.extend_from_slice(&reply);
        if self.has(Flaw::RepeatsLastPaletteReply) && slot == ColorSlot::Palette(u8::MAX) {
            self.out.extend_from_slice(&reply);
        }
    }

    /// Un reinicio: el programa deja de cambiar ese color.
    fn reset_color(&mut self, slot: ColorSlot) {
        if self.has(Flaw::NoColorResetAfterResize) && self.resized {
            return;
        }
        let first = match &self.first_colors {
            Some(first) if self.has(Flaw::ResetsToFirstColors) => Some(slot.of(first)),
            _ => None,
        };
        *self.program_colors.slot(slot) = first;
        if self.has(Flaw::RepliesToColorReset) {
            self.reply_color(slot, BEL);
        }
    }

    /// `OSC 104`, `110`, `111` o `112`: `code` es el número y `list`, lo que
    /// lleva detrás.
    fn reset_sequence(&mut self, code: &str, list: &str, terminator: &'static [u8]) {
        let ignored = match self.flaw {
            Some(Flaw::IgnoresResetsEndingInSt) => terminator == ST,
            Some(Flaw::SplitColorResetLost) => self.sequence_was_split,
            _ => false,
        };
        if ignored {
            return;
        }
        match code {
            "110" => self.reset_dynamic_color(ColorSlot::Foreground),
            "111" => self.reset_dynamic_color(ColorSlot::Background),
            "112" => self.reset_dynamic_color(ColorSlot::Cursor),
            _ => self.reset_palette(list),
        }
    }

    /// `OSC 104`, con los índices de `list` o, si no lleva ninguno, con todos.
    fn reset_palette(&mut self, list: &str) {
        if list.is_empty() && self.has(Flaw::PaletteResetIgnored) {
            return;
        }
        if list.is_empty() || self.has(Flaw::ResetOneColorResetsAll) {
            let last = if self.has(Flaw::PaletteResetOnlyAnsi) {
                15
            } else {
                u8::MAX
            };
            for index in 0..=last {
                self.reset_color(ColorSlot::Palette(index));
            }
            return;
        }
        for index in list.split(';').filter_map(|index| index.parse().ok()) {
            self.reset_color(ColorSlot::Palette(index));
            if self.has(Flaw::ResetListOnlyFirst) {
                return;
            }
        }
    }

    /// `OSC 110`, `111` o `112`.
    fn reset_dynamic_color(&mut self, slot: ColorSlot) {
        match (self.flaw, slot) {
            (Some(Flaw::DynamicResetsIgnored), _)
            | (Some(Flaw::CursorResetIgnored), ColorSlot::Cursor) => {}
            (Some(Flaw::DynamicResetRestoresAll), _)
            | (Some(Flaw::CursorResetRestoresAll), ColorSlot::Cursor) => {
                for slot in ColorSlot::DYNAMIC {
                    self.reset_color(slot);
                }
            }
            (Some(Flaw::DynamicResetsClearPalette), _) => {
                self.reset_color(slot);
                self.reset_palette("");
            }
            (Some(Flaw::BackgroundResetRestoresText), ColorSlot::Background) => {
                self.reset_color(ColorSlot::Foreground);
                self.reset_color(slot);
            }
            _ => self.reset_color(slot),
        }
    }

    /// `ESC c`. En este juguete solo reinicia los colores.
    fn full_reset(&mut self) {
        match self.flaw {
            Some(Flaw::SplitFullResetKeepsColors) if self.sequence_was_split => return,
            Some(Flaw::FullResetAtEndOfFeed) => {
                self.reset_at_end = true;
                return;
            }
            Some(Flaw::FullResetToFirstColors) => self.colors = self.first_colors.clone(),
            Some(Flaw::RepliesToFullReset) => self.reply_device_attributes(),
            _ => {}
        }
        let before = std::mem::replace(&mut self.program_colors, ProgramColors::NONE);
        match self.flaw {
            Some(Flaw::FullResetKeepsProgramColors) => {
                self.program_colors = ProgramColors {
                    palette: ProgramColors::NONE.palette,
                    ..before
                };
            }
            Some(Flaw::FullResetKeepsPalette) => self.program_colors.palette = before.palette,
            Some(Flaw::FullResetOnlyAnsi) => {
                self.program_colors.palette = before.palette;
                self.program_colors.palette[..16].fill(None);
            }
            Some(Flaw::QueryAfterFullResetSeesOldColors) => self.before_reset = Some(before),
            _ => {}
        }
    }

    // --- El intérprete -----------------------------------------------------

    fn advance(&mut self, byte: u8) {
        match std::mem::replace(&mut self.parser, Parser::Ground) {
            Parser::Ground => self.ground(byte),
            Parser::Escape => match byte {
                b'[' => self.parser = Parser::Csi(Vec::new()),
                b']' => self.parser = Parser::Osc(Vec::new()),
                b'c' => self.full_reset(),
                _ => {}
            },
            Parser::Csi(mut params) => match byte {
                0x40..=0x7e => self.csi(&params, byte),
                _ => {
                    params.push(byte);
                    self.parser = Parser::Csi(params);
                }
            },
            Parser::Osc(mut text) => match byte {
                0x07 => self.osc(&text, BEL),
                0x1b => self.parser = Parser::OscEscape(text),
                _ => {
                    text.push(byte);
                    self.parser = Parser::Osc(text);
                }
            },
            // Un `ESC \` cierra el OSC. Con cualquier otro byte, también: es
            // un terminal de juguete.
            Parser::OscEscape(text) => self.osc(&text, ST),
        }
        if matches!(self.parser, Parser::Ground) {
            self.sequence_was_split = false;
        }
    }

    fn ground(&mut self, byte: u8) {
        if byte >= 0x80 {
            self.utf8.push(byte);
            match std::str::from_utf8(&self.utf8) {
                Ok(text) => {
                    let ch = text.chars().next();
                    self.utf8.clear();
                    if let Some(ch) = ch {
                        self.print(ch);
                    }
                }
                // Le faltan bytes: se espera al siguiente.
                Err(error) if error.error_len().is_none() => {}
                Err(_) => {
                    self.utf8.clear();
                    self.print(char::REPLACEMENT_CHARACTER);
                }
            }
            return;
        }
        self.utf8.clear();
        match byte {
            0x1b => self.parser = Parser::Escape,
            b'\r' => {
                self.x = 0;
                self.pending_wrap = false;
            }
            b'\n' => {
                self.pending_wrap = false;
                self.line_feed();
                if self.has(Flaw::RepliesToText) {
                    self.out.extend_from_slice(b"\x1b[0n");
                }
            }
            0x08 => {
                self.x = self.x.saturating_sub(1);
                self.pending_wrap = false;
            }
            0x07 => self.events.push(TermEvent::Bell),
            0x20..=0x7e => self.print(char::from(byte)),
            _ => {}
        }
    }

    fn print(&mut self, ch: char) {
        if is_combining(ch) {
            self.combine(ch);
            return;
        }
        let cols = self.cols();
        let wide = is_wide(ch) && cols >= 2;
        if self.pending_wrap {
            self.wrap(!self.has(Flaw::WrapFlagNotRefreshed));
        }
        if wide && self.x == cols - 1 {
            let (x, y) = (self.x, self.y);
            let refresh = !self.has(Flaw::SpacerHeadNotRefreshed);
            let line = &mut self.screen()[y];
            line.cells[x] = ToyCell {
                width: CellWidth::SpacerHead,
                ..ToyCell::blank()
            };
            // `wrap` marca la fila como cambiada, con el hueco dentro.
            self.wrap(refresh);
        }
        let (x, y) = (self.x, self.y);
        let (fg, attrs) = (self.fg, self.attrs);
        let ignores_style = self.has(Flaw::StyleNotRefreshed);
        let line = &mut self.screen()[y];
        let cell = ToyCell {
            ch,
            extra: String::new(),
            width: if wide {
                CellWidth::Wide
            } else {
                CellWidth::Narrow
            },
            fg,
            attrs,
        };
        let old = &line.cells[x];
        let same_text = (old.ch, &old.extra, old.width) == (cell.ch, &cell.extra, cell.width);
        line.cells[x] = cell;
        if wide {
            line.cells[x + 1] = ToyCell {
                width: CellWidth::SpacerTail,
                ..ToyCell::blank()
            };
        }
        line.sanitize();
        if !(ignores_style && same_text) {
            self.dirty[y] = true;
        }
        self.x += if wide { 2 } else { 1 };
        if self.x >= cols {
            self.x = cols - 1;
            self.pending_wrap = true;
        }
    }

    /// Pega `ch` a la celda que hay antes del cursor.
    fn combine(&mut self, ch: char) {
        let mut x = if self.pending_wrap {
            self.x
        } else if let Some(x) = self.x.checked_sub(1) {
            x
        } else {
            return;
        };
        let y = self.y;
        let refresh = match self.flaw {
            Some(Flaw::CombiningNotRefreshed | Flaw::CombiningNetOnlyCursorRow) => false,
            // Con el modo 2027 encendido, el núcleo que imita sí marca la
            // fila.
            Some(Flaw::CombiningNetChecksModeAtSnapshot) => self.modes.grapheme_cluster,
            _ => true,
        };
        let line = &mut self.screen()[y];
        if line.cells[x].width == CellWidth::SpacerTail && x > 0 {
            x -= 1;
        }
        line.cells[x].extra.push(ch);
        if refresh {
            self.dirty[y] = true;
        }
    }

    /// La línea sigue en la fila de abajo. `refresh` dice si la fila que se
    /// deja, que queda marcada como ajustada, cuenta como cambiada: siempre,
    /// salvo en los fallos que la olvidan.
    fn wrap(&mut self, refresh: bool) {
        let y = self.y;
        self.screen()[y].wrapped = true;
        if refresh {
            self.dirty[y] = true;
        }
        self.x = 0;
        self.pending_wrap = false;
        self.line_feed();
    }

    fn line_feed(&mut self) {
        if self.y + 1 < self.rows() {
            self.y += 1;
            return;
        }
        if self.has(Flaw::NoScroll) {
            return;
        }
        let cols = self.cols();
        let screen = self.screen();
        let top = screen.remove(0);
        screen.push(Line::blank(cols));
        if !self.alt_active {
            self.history.push_back(top);
            if self.history.len() > self.history_cap {
                self.history.pop_front();
                self.evicted += 1;
            }
            let first = self.first_line();
            self.view = match self.view {
                Some(line) if self.has(Flaw::OutputMovesTheView) => Some(line + 1),
                Some(line) if line < first => {
                    (!self.has(Flaw::EvictionReturnsToTheScreen)).then_some(first)
                }
                view => view,
            };
        }
        if self.has(Flaw::ScrollMarksOnlyLastRow) {
            let last = self.rows() - 1;
            self.dirty[last] = true;
        } else {
            self.mark_all_dirty();
        }
    }

    fn csi(&mut self, params: &[u8], action: u8) {
        let private = params.first() == Some(&b'?');
        let numbers: Vec<usize> = params
            .split(|byte| *byte == b';')
            .map(|field| {
                field
                    .iter()
                    .filter(|byte| byte.is_ascii_digit())
                    .fold(0usize, |number, digit| {
                        number
                            .saturating_mul(10)
                            .saturating_add(usize::from(digit - b'0'))
                    })
            })
            .collect();
        let first = numbers.first().copied().unwrap_or(0);
        match (private, action) {
            (true, b'h') => numbers.iter().for_each(|mode| self.set_mode(*mode, true)),
            (true, b'l') => numbers.iter().for_each(|mode| self.set_mode(*mode, false)),
            (false, b'n') if first == 6 => {
                if self.has(Flaw::QueryDropsChanges) {
                    self.drop_changes();
                }
                if self.has(Flaw::RepliesAtEndOfFeed) {
                    self.pending_queries += 1;
                } else {
                    self.reply_cursor_position();
                }
            }
            (false, b'c') if first == 0 => self.reply_device_attributes(),
            (false, b'H' | b'f') => {
                let column = numbers.get(1).copied().unwrap_or(0);
                self.y = first.max(1).min(self.rows()) - 1;
                self.x = column.max(1).min(self.cols()) - 1;
                self.pending_wrap = false;
            }
            (false, b'K') => {
                let (x, y) = (self.x, self.y);
                self.erase(y, first, x);
            }
            (false, b'J') => {
                let (x, y) = (self.x, self.y);
                match first {
                    0 => {
                        self.erase(y, 0, x);
                        for below in y + 1..self.rows() {
                            self.erase(below, 2, 0);
                        }
                    }
                    2 => {
                        for row in 0..self.rows() {
                            self.erase(row, 2, 0);
                        }
                    }
                    // La alternativa no tiene historial que borrar.
                    3 if !self.alt_active => self.clear_history(),
                    _ => {}
                }
            }
            (false, b'm') => {
                for number in numbers {
                    match number {
                        0 => {
                            self.fg = Color::Default;
                            self.attrs = CellAttrs::NONE;
                        }
                        1 => self.attrs = self.attrs | CellAttrs::BOLD,
                        22 => self.attrs = CellAttrs::NONE,
                        30..=37 => {
                            self.fg = Color::Indexed(u8::try_from(number - 30).unwrap_or(0));
                        }
                        39 => self.fg = Color::Default,
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }

    /// Borra parte de la fila `y`: desde `x` hasta el final (`how` 0), desde
    /// el principio hasta `x` (1) o entera (2).
    fn erase(&mut self, y: usize, how: usize, x: usize) {
        let cols = self.cols();
        let range = match how {
            0 => x..cols,
            1 => 0..(x + 1).min(cols),
            2 => 0..cols,
            _ => return,
        };
        let line = &mut self.screen()[y];
        for cell in &mut line.cells[range] {
            *cell = ToyCell::blank();
        }
        if how != 1 {
            line.wrapped = false;
        }
        line.sanitize();
        if !self.has(Flaw::EraseNotRefreshed) {
            self.dirty[y] = true;
        }
    }

    fn set_mode(&mut self, mode: usize, on: bool) {
        let tracking = |wanted: MouseTracking| {
            if on { wanted } else { MouseTracking::Off }
        };
        match mode {
            1 => self.modes.app_cursor = on,
            9 => self.modes.mouse_tracking = tracking(MouseTracking::X10),
            25 => self.cursor_visible = on,
            1000 => self.modes.mouse_tracking = tracking(MouseTracking::Normal),
            1002 => self.modes.mouse_tracking = tracking(MouseTracking::Button),
            1003 => self.modes.mouse_tracking = tracking(MouseTracking::Any),
            1004 => self.modes.focus_events = on,
            1007 => self.modes.alternate_scroll = on,
            1049 if on != self.alt_active => {
                if on {
                    self.saved_cursor = (self.x, self.y);
                    let (cols, rows) = (self.cols(), self.rows());
                    self.alt = vec![Line::blank(cols); rows];
                } else {
                    (self.x, self.y) = self.saved_cursor;
                }
                if self.has(Flaw::AltScreenForgetsTheView) {
                    self.view = None;
                }
                self.pending_wrap = false;
                self.alt_active = on;
                self.modes.alt_screen = on;
                if !self.has(Flaw::AltScreenSwitchNotRefreshed) {
                    self.mark_all_dirty();
                }
            }
            2004 => self.modes.bracketed_paste = on,
            2026 => {
                let was_on = self.modes.sync_output;
                self.modes.sync_output = on;
                if on {
                    if !(self.has(Flaw::OpensOnlyOnModeChange) && was_on) {
                        self.open_hold();
                    }
                } else {
                    self.close_hold();
                }
            }
            2027 => self.modes.grapheme_cluster = on,
            2031 => self.modes.color_scheme_reports = on,
            2048 => {
                if on
                    && !self.modes.in_band_size_reports
                    && let Some(cell_px) = self.report_on_enable
                {
                    let report = in_band_size_report(self.size, cell_px);
                    self.out.extend_from_slice(&report);
                }
                self.modes.in_band_size_reports = on;
            }
            9001 => self.modes.win32_input = on,
            _ => {}
        }
    }

    /// `terminator` es el final con el que llegó.
    fn osc(&mut self, text: &[u8], terminator: &'static [u8]) {
        let text = String::from_utf8_lossy(text);
        // Los reinicios de color pueden no llevar nada detrás del número.
        let (code, value) = text.split_once(';').unwrap_or((&text, ""));
        match code {
            "0" | "2" => {
                self.title = value.to_owned();
                self.events.push(TermEvent::Title(value.to_owned()));
            }
            "7" => self.events.push(TermEvent::Cwd(value.to_owned())),
            "4" => {
                if let Some((index, value)) = value.split_once(';')
                    && let Ok(index) = index.parse()
                {
                    self.color_sequence(ColorSlot::Palette(index), value, terminator);
                }
            }
            "10" => self.color_sequence(ColorSlot::Foreground, value, terminator),
            "11" => self.color_sequence(ColorSlot::Background, value, terminator),
            "12" => self.color_sequence(ColorSlot::Cursor, value, terminator),
            "104" | "110" | "111" | "112" => self.reset_sequence(code, value, terminator),
            _ => {}
        }
    }

    // --- El fotograma ------------------------------------------------------

    fn render_row(&self, y: usize) -> FrameRow {
        let screen = if self.alt_active {
            &self.alt
        } else {
            &self.main
        };
        let offset = self.screen_offset();
        let mut past;
        let line = if let Some(y) = y.checked_sub(offset) {
            &screen[y]
        } else {
            // El historial conserva el ancho que tenía cada fila al salir de
            // la pantalla.
            past = self.history[self.history.len() - offset + y].clone();
            past.cells.resize(self.cols(), ToyCell::blank());
            past.sanitize();
            if self.has(Flaw::HistoryWithoutStyle) {
                for cell in &mut past.cells {
                    (cell.fg, cell.attrs) = (Color::Default, CellAttrs::NONE);
                }
            }
            &past
        };
        let mut graphemes = Vec::new();
        let cells = line
            .cells
            .iter()
            .map(|cell| {
                let fg = match (&self.colors, cell.fg) {
                    (Some(colors), Color::Default) if self.has(Flaw::SetColorsChangesFrame) => {
                        colors.foreground.into()
                    }
                    _ => cell.fg,
                };
                let grapheme = if cell.extra.is_empty() {
                    0
                } else {
                    graphemes.push(format!("{}{}", cell.ch, cell.extra));
                    u16::try_from(graphemes.len()).unwrap_or(0)
                };
                Cell {
                    ch: cell.ch,
                    grapheme,
                    width: cell.width,
                    fg,
                    attrs: cell.attrs,
                    ..Cell::BLANK
                }
            })
            .collect();
        FrameRow {
            y: u16::try_from(y).unwrap_or(u16::MAX),
            wrapped: line.wrapped,
            cells,
            graphemes,
            links: Vec::new(),
        }
    }

    fn frame(
        &self,
        size: GridSize,
        full: bool,
        rows: Vec<FrameRow>,
        cursor: (usize, usize),
    ) -> Frame {
        let (top_line, lines) = self.frame_numbering();
        let top_line = self.away().unwrap_or(top_line);
        let mut cursor = self.cursor_at(cursor);
        if !self.has(Flaw::CursorIgnoresTheView) {
            // El cursor va con su línea.
            let y = usize::from(cursor.y) + self.screen_offset();
            let last = self.size.rows() - 1;
            if y > usize::from(last) && !self.has(Flaw::CursorSeenAwayFromItsLine) {
                cursor.visible = false;
            }
            if self.screen_offset() > 0 {
                cursor.y = u16::try_from(y).unwrap_or(last).min(last);
            }
        }
        Frame {
            size,
            full,
            rows,
            cursor,
            modes: self.modes,
            // Con una retención, este fotograma solo sale si tiene que ser
            // completo (el primero, o tras un cambio de tamaño), o por un
            // fallo.
            sync_held: self.has(Flaw::AlwaysSyncHeld) || self.held(),
            title: self.title.clone(),
            top_line,
            lines,
        }
    }
}

impl TerminalBackend for ToyBackend {
    fn feed(&mut self, bytes: &[u8], replies: &mut Vec<u8>) -> Result<()> {
        if self.has(Flaw::ClearsReplies) {
            replies.clear();
        }
        if self.has(Flaw::ForgetsSplitSequences) {
            self.parser = Parser::Ground;
            self.utf8.clear();
        }
        if self.has(Flaw::PartialOnlyLastFeed) {
            // Lo que cambió en los `feed` anteriores se da por entregado.
            self.drop_changes();
        }
        if self.has(Flaw::PartialAfterResizeAndFeed) && self.resize_pending {
            // Olvida que el fotograma siguiente al `resize` tocaba completo.
            self.force_full = false;
        }
        if self.has(Flaw::FeedResetsStyle) {
            self.fg = Color::Default;
            self.attrs = CellAttrs::NONE;
        }
        self.read_since_feed.set(false);
        self.closed_in_feed = false;
        self.opened_in_feed = false;
        self.sequence_was_split = self.parser != Parser::Ground;
        if self.has(Flaw::OutputReturnsToTheScreen) {
            self.set_view(None);
        }
        for byte in bytes {
            self.advance(*byte);
        }
        if self.has(Flaw::AnswersUnfinishedQuery)
            && let Parser::Osc(text) = &self.parser
            && text.ends_with(b";?")
        {
            let text = text.clone();
            self.parser = Parser::Ground;
            self.osc(&text, BEL);
        }
        if self.has(Flaw::SplitTerminatorLosesQuery)
            && matches!(&self.parser, Parser::OscEscape(text) if text.ends_with(b";?"))
        {
            self.parser = Parser::Ground;
        }
        for (slot, terminator) in std::mem::take(&mut self.pending_colors) {
            self.reply_color(slot, terminator);
        }
        if std::mem::take(&mut self.reset_at_end) {
            self.program_colors = ProgramColors::NONE;
        }
        self.before_reset = None;
        if self.has(Flaw::CloseWinsInFeed) && self.closed_in_feed {
            self.sync.close();
        }
        if self.has(Flaw::HoldResumesAfterExpiry) && self.modes.sync_output {
            self.sync.open();
        }
        if self.has(Flaw::Utf8KeepsTwoBytes) && self.utf8.len() > 2 {
            self.utf8.clear();
        }
        for _ in 0..std::mem::take(&mut self.pending_queries) {
            self.reply_cursor_position();
        }
        self.out.append(&mut self.color_replies);
        let mut out = std::mem::take(&mut self.out);
        if self.has(Flaw::HoldDelaysReplies) {
            if self.held() {
                self.held_replies.append(&mut out);
            } else {
                let mut held = std::mem::take(&mut self.held_replies);
                held.append(&mut out);
                out = held;
            }
        }
        if self.has(Flaw::NoReplyAfterResize) && self.resized {
            out.clear();
        }
        if self.swallow_next && !out.is_empty() {
            // La toma por el aviso de tamaño, y la descarta.
            out.clear();
            self.swallow_next = false;
        }
        // Lo que un fallo dejó para más tarde sale ahora. Sin fallo no hay
        // nada.
        if !(self.has(Flaw::RepeatsReplyAfterDrain) && bytes.is_empty()) {
            replies.append(&mut self.late);
        }
        let delayed = match self.flaw {
            Some(Flaw::LateReply) => true,
            Some(Flaw::LateReplyAfterSnapshot) => self.snapshots > 0,
            _ => false,
        };
        if delayed {
            self.late = out;
        } else {
            replies.extend_from_slice(&out);
            if self.has(Flaw::RepeatsReply) {
                self.late = out;
            } else if !out.is_empty() {
                // Solo la usan los fallos que la repiten.
                self.last_reply = out;
            }
        }
        // Lo que un fallo retrasó en este `feed` sale en el siguiente.
        self.late.append(&mut self.deferred);
        Ok(())
    }

    fn resize(&mut self, size: GridSize, cell_px: CellPixels) -> Result<()> {
        if self.report_on_enable.is_some() {
            self.report_on_enable = Some(cell_px);
        }
        if size == self.size {
            if self.has(Flaw::SameSizeResizeDropsChanges) {
                self.drop_changes();
            }
            if self.has(Flaw::LateSizeReportSameSize) && self.modes.in_band_size_reports {
                self.late
                    .extend_from_slice(&in_band_size_report(size, cell_px));
            }
            if self.has(Flaw::SameSizeResizeCloses) {
                self.sync.close();
            }
            return Ok(());
        }
        self.resized = true;
        self.resize_pending = true;
        match self.flaw {
            Some(Flaw::ResizeForgetsDefaultColors) => self.colors = None,
            Some(Flaw::ResizeForgetsProgramColors) if size.cols() < self.size.cols() => {
                self.program_colors = ProgramColors::NONE;
            }
            _ => {}
        }
        self.most_rows = self.most_rows.max(size.rows());
        if self.has(Flaw::ResizeKeepsDeadline) {
            self.stale_deadline = self.sync.deadline().or(self.stale_deadline);
        }
        // Un cambio de tamaño cierra la retención, como en libghostty.
        if !self.has(Flaw::ResizeKeepsHold) {
            self.sync.close();
            self.untimed_hold = false;
        }
        if self.has(Flaw::LateSizeReport) && self.modes.in_band_size_reports {
            self.late
                .extend_from_slice(&in_band_size_report(size, cell_px));
        }
        if self.has(Flaw::SwallowsReplyAfterResize) && !self.modes.in_band_size_reports {
            self.swallow_next = true;
        }
        if self.has(Flaw::ResizeResetsParser) {
            self.parser = Parser::Ground;
            self.utf8.clear();
        }
        if self.has(Flaw::ResizeKeepsSize) {
            self.force_full = true;
            return Ok(());
        }
        // Encoge: ninguna de las dos medidas crece.
        let shrinks = size.cols() <= self.size.cols() && size.rows() <= self.size.rows();
        let cols = usize::from(size.cols());
        let rows = usize::from(size.rows());
        let clears = self.has(Flaw::ResizeClearsScreen);
        for screen in [&mut self.main, &mut self.alt] {
            screen.resize(rows, Line::blank(cols));
            for line in screen.iter_mut() {
                line.cells.resize(cols, ToyCell::blank());
                line.sanitize();
                if clears {
                    *line = Line::blank(cols);
                }
            }
        }
        self.size = size;
        if self.has(Flaw::ResizeReturnsToTheScreen) {
            self.view = None;
        }
        self.x = self.x.min(cols - 1);
        self.y = self.y.min(rows - 1);
        if self.has(Flaw::ResizeHomesCursor) {
            (self.x, self.y) = (0, 0);
        }
        self.pending_wrap = false;
        let stale = self.has(Flaw::ShrinkKeepsStaleRows) && shrinks && self.snapshots > 0;
        if stale {
            self.cache.truncate(rows);
            for row in &mut self.cache {
                row.cells.truncate(cols);
            }
        } else {
            self.cache = (0..rows).map(|y| self.render_row(y)).collect();
        }
        // La caché ya tiene las filas del tamaño nuevo: lo que cambie después
        // lo marca el `feed` que lo cambie.
        self.dirty = vec![false; rows];
        let partial =
            self.has(Flaw::PartialAfterResize) || (self.has(Flaw::PartialAfterShrink) && shrinks);
        if !partial {
            self.force_full = true;
        }
        if self.has(Flaw::PartialAfterRoundTrip) && self.snapshots > 0 {
            // Si toca un fotograma completo lo decide `snapshot`, comparando
            // el tamaño con el del fotograma anterior.
            self.force_full = false;
        }
        // Solo con un fotograma pedido antes: si no, el backend de
        // referencia, que no lo pide, tendría el mismo fallo.
        let keeps = self.has(Flaw::ResizeFrameMissesLaterFeed) && shrinks && self.snapshots > 0;
        self.resize_rows = keeps.then(|| (0..rows).map(|y| self.render_row(y)).collect());
        Ok(())
    }

    fn snapshot(&mut self, kind: SnapshotKind) -> Result<Frame> {
        // Con una retención, nada nuevo, salvo que toque un fotograma
        // completo porque no hay uno anterior de este tamaño.
        let must_be_full =
            self.force_full && !(self.has(Flaw::HeldFirstFrameBlank) && self.snapshots == 0);
        let live = self.has(Flaw::HeldFrameBringsRows)
            || (self.has(Flaw::ScrollBreaksTheHold) && self.away().is_some())
            || (self.has(Flaw::HeldFullIsLive) && kind == SnapshotKind::Full)
            || (self.has(Flaw::HoldBeforeFirstFrameIsLive) && self.opened_before_first_frame);
        if self.held() && !must_be_full && !live {
            return Ok(self.held_frame(kind));
        }
        if self.has(Flaw::RepeatsReplyAfterSnapshot) {
            self.late = std::mem::take(&mut self.last_reply);
        }
        if self.has(Flaw::SnapshotResetsParser) {
            self.parser = Parser::Ground;
        }
        if self.has(Flaw::SnapshotDropsPendingUtf8) {
            self.utf8.clear();
        }
        // Solo se pone con los fallos en los que leer las líneas se lleva
        // las filas cambiadas.
        if self.read_since_feed.take() {
            self.drop_changes();
        }
        if self.has(Flaw::CombiningNetOnlyCursorRow) {
            let y = self.y;
            self.dirty[y] = true;
        }
        if self.has(Flaw::CombiningNetChecksModeAtSnapshot) && !self.modes.grapheme_cluster {
            self.mark_all_dirty();
            self.force_full = true;
        }
        if self.has(Flaw::PartialAfterRoundTrip) {
            if self.frame_size != Some(self.size) {
                self.force_full = true;
            }
            self.frame_size = Some(self.size);
        }
        self.resize_pending = false;
        // `dirty` cuenta filas de la pantalla. Si no es lo que se ve, van
        // todas.
        if self.away().is_some()
            && self.dirty.contains(&true)
            && !self.has(Flaw::ChangesIgnoreTheView)
        {
            self.mark_all_dirty();
        }
        let mut changed: Vec<usize> = (0..self.rows()).filter(|y| self.dirty[*y]).collect();
        self.dirty.fill(false);
        if self.has(Flaw::FrozenAfterFirstFrame) && self.snapshots > 0 {
            changed.clear();
        }
        let before = self.has(Flaw::StaleFrame).then(|| self.cache.clone());
        for y in &changed {
            self.cache[*y] = self.render_row(*y);
        }
        let asked_full = kind == SnapshotKind::Full && !self.has(Flaw::PartialWhenFullAsked);
        let full = asked_full || self.force_full;
        self.force_full = false;
        let mut rows = match before {
            Some(before) if full => before,
            Some(before) => changed.iter().map(|y| before[*y].clone()).collect(),
            None if full => self.cache.clone(),
            None => changed.iter().map(|y| self.cache[*y].clone()).collect(),
        };
        if let Some(at_resize) = self.resize_rows.take()
            && full
        {
            rows = at_resize;
        }
        let mut size = self.size;
        if !full {
            if self.has(Flaw::PartialForgetsRow) {
                rows.pop();
            }
            if self.has(Flaw::EmptyPartialAfterFull) && self.after_full {
                rows.clear();
            }
            if self.has(Flaw::NewRowsNotTracked) {
                rows.retain(|row| row.y < self.initial_rows);
            }
            if self.has(Flaw::PartialOfAnotherWidth)
                && let Ok(narrower) = GridSize::new(size.cols() - 1, size.rows())
            {
                for row in &mut rows {
                    row.cells.pop();
                }
                size = narrower;
            }
        }
        if self.has(Flaw::ShortRow) {
            for row in &mut rows {
                row.cells.pop();
            }
        }
        self.snapshots += 1;
        self.after_full = kind == SnapshotKind::Full;
        let previous = self.frame_cursor.replace((self.x, self.y));
        let cursor = self.frame_cursor(previous);
        let mut frame = self.frame(size, full, rows, cursor);
        let needs_row = matches!(
            self.flaw,
            Some(
                Flaw::CursorNeedsChangedRow
                    | Flaw::TitleNeedsChangedRow
                    | Flaw::ModesNeedChangedRow
            )
        );
        if needs_row {
            if frame.full || !frame.rows.is_empty() {
                self.shown = Some((frame.cursor, frame.modes, frame.title.clone()));
            } else if let Some((cursor, modes, title)) = &self.shown {
                match self.flaw {
                    Some(Flaw::CursorNeedsChangedRow) => frame.cursor = *cursor,
                    Some(Flaw::ModesNeedChangedRow) => frame.modes = *modes,
                    _ => frame.title.clone_from(title),
                }
            }
        }
        if frame.full || !self.has(Flaw::ShownOnlyOnFullFrames) {
            self.shown_frame = Some(Shown {
                cursor: frame.cursor,
                title: frame.title.clone(),
                top_line: frame.top_line,
                lines: frame.lines,
                modes: frame.modes,
            });
        }
        Ok(frame)
    }

    fn encode_input(&mut self, ev: &InputEvent, out: &mut Vec<u8>) -> Result<()> {
        if self.has(Flaw::EncodeDropsChanges) {
            self.drop_changes();
        }
        match ev {
            InputEvent::Key(key) if key_encoding(&self.modes, self.input) == KeyEncoding::Win32 => {
                encode_win32_key(key, out);
            }
            InputEvent::Key(key) if key.action != KeyAction::Release => {
                match (&key.text, key.key) {
                    (Some(text), _) => out.extend_from_slice(text.as_bytes()),
                    (None, Key::Enter) => out.push(b'\r'),
                    (None, Key::Tab) => out.push(b'\t'),
                    (None, Key::Escape) => out.push(0x1b),
                    (None, Key::Backspace) => out.push(0x7f),
                    _ => {}
                }
            }
            InputEvent::Paste(text) if self.modes.bracketed_paste => {
                out.extend_from_slice(b"\x1b[200~");
                out.extend_from_slice(text.as_bytes());
                out.extend_from_slice(b"\x1b[201~");
            }
            InputEvent::Paste(text) => out.extend_from_slice(text.as_bytes()),
            InputEvent::Focus(gained) if self.modes.focus_events => {
                out.extend_from_slice(if *gained { b"\x1b[I" } else { b"\x1b[O" });
            }
            InputEvent::Key(_) | InputEvent::Mouse(_) | InputEvent::Focus(_) => {}
        }
        Ok(())
    }

    fn drain_events(&mut self) -> Vec<TermEvent> {
        if self.has(Flaw::RepeatsReplyAfterDrain) {
            self.late = std::mem::take(&mut self.last_reply);
        }
        if self.has(Flaw::DrainDropsChanges) {
            self.drop_changes();
        }
        std::mem::take(&mut self.events)
    }

    fn next_deadline(&self) -> Option<Instant> {
        match self.flaw {
            Some(Flaw::DeadlineWithoutHold) => self.sync.deadline().or_else(|| {
                self.last_tick
                    .and_then(|now| now.checked_add(SYNC_HOLD_TIMEOUT))
            }),
            Some(Flaw::CloseKeepsDeadline | Flaw::ResizeKeepsDeadline) => {
                self.sync.deadline().or(self.stale_deadline)
            }
            _ => self.sync.deadline(),
        }
    }

    fn tick(&mut self, now: Instant) {
        let was_held = self.sync.is_held();
        let earlier = self.last_tick.is_some_and(|last| now < last);
        match self.flaw {
            // Solo le da la hora para vencerla: la retención se abre con la
            // primera que recibió.
            Some(Flaw::DeadlineFromFirstTick) if self.last_tick.is_some() && !was_held => {}
            Some(Flaw::DeadlineRestartsOnTick) if was_held => {
                self.sync.close();
                self.sync.tick(now);
                self.sync.open();
            }
            Some(Flaw::ExpiresOnAnyTick) if was_held => {
                self.sync.close();
                self.sync.tick(now);
            }
            Some(Flaw::ExpiresOneMsEarly) if was_held => {
                let early = now.checked_add(Duration::from_millis(1)).unwrap_or(now);
                self.sync.tick(early);
            }
            Some(Flaw::NeverExpires) if was_held => {}
            Some(Flaw::EarlierTickMovesClock) if earlier && !was_held => {
                self.sync = SyncHold::new();
                self.sync.tick(now);
            }
            _ => self.sync.tick(now),
        }
        if self.has(Flaw::EarlierTickReleasesFrames) && earlier && self.sync.is_held() {
            self.released = true;
        }
        if was_held && !self.sync.is_held() {
            self.expired_once = true;
            if self.has(Flaw::ExpiryResetsMode) {
                self.modes.sync_output = false;
            }
        }
        self.last_tick = Some(now);
    }

    fn set_color_scheme(&mut self, scheme: ColorScheme) -> Result<()> {
        self.scheme = scheme;
        Ok(())
    }

    fn set_default_colors(&mut self, colors: &TerminalColors) -> Result<()> {
        self.first_colors.get_or_insert_with(|| colors.clone());
        let mut colors = colors.clone();
        // Los `count` primeros de la paleta nueva y los demás de `rest`.
        let first = |count: usize, rest: &Palette| {
            let mut mixed = *rest.colors();
            mixed[..count].copy_from_slice(&colors.palette.colors()[..count]);
            Palette::new(mixed)
        };
        match (self.flaw, &self.colors) {
            (Some(Flaw::IgnoresDefaultColors), _) | (Some(Flaw::KeepsFirstColors), Some(_)) => {
                return Ok(());
            }
            (Some(Flaw::OnlyAnsiColors), _) => {
                colors.palette = first(16, &Palette::xterm([Rgb::default(); 16]));
            }
            (Some(Flaw::LaterColorsKeepGrays), Some(old)) => {
                colors.palette = first(232, &old.palette);
            }
            (Some(Flaw::SetColorsWritesNotice), Some(_)) if self.modes.color_scheme_reports => {
                self.late.extend_from_slice(self.scheme.report());
            }
            (Some(Flaw::SetColorsDropsSplitQuery), Some(_)) => self.parser = Parser::Ground,
            (Some(Flaw::SetColorsDropsChanges), Some(_)) => self.drop_changes(),
            (Some(Flaw::SetColorsDropsProgramColors), Some(_)) => {
                self.program_colors = ProgramColors::NONE;
            }
            (Some(Flaw::ProgramPaletteBlocksDefaults), Some(old))
                if self.program_colors.palette != ProgramColors::NONE.palette =>
            {
                colors.palette = old.palette.clone();
            }
            (Some(Flaw::SetColorsChangesFrame), _) => self.mark_all_dirty(),
            _ => {}
        }
        self.colors = Some(colors);
        Ok(())
    }

    fn line_bounds(&self) -> LineBounds {
        if self.has(Flaw::LineBoundsDropsChanges) {
            self.read_since_feed.set(true);
        }
        let kept = self.kept_lines();
        match self.flaw {
            Some(
                Flaw::LinesFromOne | Flaw::LastLineExclusive | Flaw::LastLineCountsHistoryTwice,
            ) => self.frame_numbering().1,
            Some(Flaw::LineBoundsExclusive) => LineBounds {
                first: kept.first,
                last: kept.last + 1,
            },
            Some(Flaw::LineBoundsFirstOff) => LineBounds {
                first: kept.first + 1,
                last: kept.last,
            },
            Some(Flaw::StaleLineBounds) => LineBounds {
                first: 0,
                last: u64::from(self.size.rows() - 1),
            },
            Some(Flaw::StaleLineBoundsAfterResize) => LineBounds {
                first: kept.first,
                last: self.top_line() + u64::from(self.initial_rows - 1),
            },
            Some(Flaw::LineBoundsIgnoreShrink) => LineBounds {
                first: kept.first,
                last: self.top_line() + u64::from(self.most_rows - 1),
            },
            Some(Flaw::LineBoundsFollowTheView) => LineBounds {
                first: kept.first,
                last: kept.last - self.screen_offset() as u64,
            },
            _ => kept,
        }
    }

    fn scroll(&mut self, to: Scroll) -> Result<()> {
        let frozen = match self.flaw {
            Some(Flaw::ScrollIgnored) => true,
            Some(Flaw::ScrollLostDuringTheHold) => self.held(),
            Some(Flaw::BottomIgnoredInAltScreen) => self.alt_active,
            _ => false,
        };
        // La alternativa no tiene historial. Abajo es abajo en las dos.
        if frozen || (self.alt_active && to != Scroll::Bottom) {
            return Ok(());
        }
        let screen_top = self.top_line();
        let first = self.first_line();
        let mut view = to.target(self.view.unwrap_or(screen_top), first, screen_top);
        match self.flaw {
            Some(Flaw::ScrollStopsBeforeTheOldest) => {
                view = view.map(|line| line.max(first + 1));
            }
            Some(Flaw::ScrollNeverReachesTheScreen) if !self.history.is_empty() => {
                view = view.or(self.view.map(|_| screen_top - 1));
            }
            Some(Flaw::ScrollRingsTheBell) => self.events.push(TermEvent::Bell),
            _ => {}
        }
        self.set_view(view);
        Ok(())
    }

    fn scrollback_text(&self, range: LineRange) -> String {
        if self.has(Flaw::ScrollbackTextDropsChanges) {
            self.read_since_feed.set(true);
        }
        let mut kept = self.kept_lines();
        if self.has(Flaw::ScrollbackTextFollowsTheView) {
            kept.last -= self.screen_offset() as u64;
        }
        let range = range.clamp_to(kept);
        let mut text = String::new();
        for number in range.start..range.end {
            let Some(line) = self.line_at(&self.main, number) else {
                continue;
            };
            text.push_str(&line.text());
            if !line.wrapped && number + 1 < range.end {
                text.push('\n');
            }
        }
        text
    }

    fn text(&self, span: TextSpan) -> Result<String> {
        if self.has(Flaw::TextDropsChanges) {
            self.read_since_feed.set(true);
        }
        let mut kept = self.kept_lines();
        if self.has(Flaw::TextFollowsTheView) {
            kept.last -= self.screen_offset() as u64;
        }
        let missing = !kept.contains(span.from.line) || !kept.contains(span.to.line);
        let nothing = match self.flaw {
            Some(Flaw::TextNeedsTheOrder) => span.to < span.from,
            Some(Flaw::TextNeedsBothCells) => missing,
            _ => false,
        };
        let span = span.clamp_to(kept, self.size.cols());
        let Some(TextSpan { from, to }) = span.filter(|_| !nothing) else {
            return Ok(String::new());
        };
        let screen = if self.alt_active && !self.has(Flaw::TextReadsTheMainScreen) {
            &self.alt
        } else {
            &self.main
        };
        let mut text = String::new();
        for number in from.line..=to.line {
            let Some(line) = self.line_at(screen, number) else {
                continue;
            };
            // El historial conserva el ancho que tenía cada fila.
            let width = line.cells.len();
            let mut first = 0;
            if number == from.line {
                first = usize::from(from.col).min(width - 1);
                let is_tail = line.cells[first].width == CellWidth::SpacerTail;
                first -= usize::from(is_tail && !self.has(Flaw::TextSplitsWideChars));
            }
            let mut end = width;
            if number == to.line {
                end = (usize::from(to.col) + 1).min(width);
                end -= usize::from(self.has(Flaw::TextWithoutTheLastCell));
                end = end.max(first);
            }
            text += &Line::text_of(&line.cells[first..end]);
            let breaks = !line.wrapped || self.has(Flaw::TextBreaksWrappedLines);
            if number < to.line && breaks {
                text = format!("{}\n", text.trim_end_matches(' '));
            }
            let last = &line.cells[end.saturating_sub(1)];
            if number == to.line
                && last.width == CellWidth::SpacerHead
                && self.has(Flaw::TextTakesTheNextWideChar)
                && let Some(next) = self.line_at(screen, number + 1)
            {
                text += &Line::text_of(&next.cells[..1]);
            }
        }
        Ok(text.trim_end_matches(' ').to_owned())
    }
}

/// Un color escrito como `#rrggbb` o como `rgb:rr/gg/bb`. Las demás formas
/// no las entiende.
fn parse_color(text: &str) -> Option<Rgb> {
    let digits = if let Some(hex) = text.strip_prefix('#') {
        hex.to_owned()
    } else {
        let channels: Vec<&str> = text.strip_prefix("rgb:")?.split('/').collect();
        if channels.len() != 3 || channels.iter().any(|channel| channel.len() != 2) {
            return None;
        }
        channels.concat()
    };
    if digits.len() != 6 || !digits.bytes().all(|digit| digit.is_ascii_hexdigit()) {
        return None;
    }
    let [_, r, g, b] = u32::from_str_radix(&digits, 16).ok()?.to_be_bytes();
    Some(Rgb::new(r, g, b))
}

/// Caracteres que no ocupan celda y se pegan a la anterior. Solo los que
/// usan los tests.
fn is_combining(ch: char) -> bool {
    matches!(
        ch,
        '\u{0300}'..='\u{036F}'
            | '\u{0E31}'
            | '\u{0E34}'..='\u{0E3A}'
            | '\u{0E47}'..='\u{0E4E}'
            | '\u{200B}'..='\u{200D}'
            | '\u{FE00}'..='\u{FE0F}'
    )
}

/// Caracteres de dos columnas. Solo unos cuantos bloques.
fn is_wide(ch: char) -> bool {
    matches!(
        ch,
        '\u{1100}'..='\u{115F}'
            | '\u{2E80}'..='\u{A4CF}'
            | '\u{AC00}'..='\u{D7A3}'
            | '\u{F900}'..='\u{FAFF}'
            | '\u{FF00}'..='\u{FF60}'
            | '\u{1F300}'..='\u{1FAFF}'
            | '\u{20000}'..='\u{3FFFD}'
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{KeyEvent, Modifiers};

    fn size(cols: u16, rows: u16) -> GridSize {
        GridSize::new(cols, rows).unwrap()
    }

    fn fed(cols: u16, rows: u16, bytes: &[u8]) -> ToyBackend {
        let mut backend = ToyBackend::new(size(cols, rows));
        backend.feed(bytes, &mut Vec::new()).unwrap();
        backend
    }

    fn texts(frame: &Frame) -> Vec<String> {
        frame
            .rows
            .iter()
            .map(|row| row.text().trim_end().to_owned())
            .collect()
    }

    #[test]
    fn escribe_texto_y_salta_de_linea() {
        let mut backend = fed(10, 3, b"hola\r\nmundo");
        let frame = backend.snapshot(SnapshotKind::Full).unwrap();
        frame.validate().unwrap();
        assert_eq!(texts(&frame), ["hola", "mundo", ""]);
        assert_eq!((frame.cursor.x, frame.cursor.y), (5, 1));
    }

    #[test]
    fn ajusta_la_linea_al_llegar_al_borde() {
        let mut backend = fed(5, 3, b"abcdefg");
        let frame = backend.snapshot(SnapshotKind::Full).unwrap();
        frame.validate().unwrap();
        assert_eq!(texts(&frame), ["abcde", "fg", ""]);
        assert!(frame.rows[0].wrapped);
        assert!(!frame.rows[1].wrapped);
        assert_eq!(backend.scrollback_text(LineRange::new(0, 2)), "abcdefg");
    }

    #[test]
    fn un_caracter_ancho_ocupa_dos_celdas_y_no_se_parte_en_el_borde() {
        let mut backend = fed(4, 3, "a世b界".as_bytes());
        let frame = backend.snapshot(SnapshotKind::Full).unwrap();
        frame.validate().unwrap();
        assert_eq!(texts(&frame), ["a世b", "界", ""]);
        let widths: Vec<CellWidth> = frame.rows[0].cells.iter().map(|cell| cell.width).collect();
        assert_eq!(
            widths,
            [
                CellWidth::Narrow,
                CellWidth::Wide,
                CellWidth::SpacerTail,
                CellWidth::Narrow
            ]
        );

        // «界» no cabe en la última columna: queda un hueco y baja de fila.
        let mut backend = fed(4, 3, "abc界".as_bytes());
        let frame = backend.snapshot(SnapshotKind::Full).unwrap();
        frame.validate().unwrap();
        assert_eq!(frame.rows[0].cells[3].width, CellWidth::SpacerHead);
        assert_eq!(texts(&frame), ["abc", "界", ""]);

        // Escribir encima de media letra ancha borra la otra media.
        let mut backend = fed(4, 3, "世\rx".as_bytes());
        let frame = backend.snapshot(SnapshotKind::Full).unwrap();
        frame.validate().unwrap();
        assert_eq!(texts(&frame), ["x", "", ""]);
    }

    #[test]
    fn un_caracter_que_se_combina_va_al_grafema_de_la_celda_anterior() {
        let mut backend = fed(10, 2, "e\u{301}x".as_bytes());
        let frame = backend.snapshot(SnapshotKind::Full).unwrap();
        frame.validate().unwrap();
        let row = &frame.rows[0];
        assert_eq!(row.graphemes, ["e\u{301}"]);
        assert_eq!(row.grapheme_of(&row.cells[0]), Some("e\u{301}"));
        assert_eq!(row.grapheme_of(&row.cells[1]), None);
        assert_eq!(row.text().trim_end(), "e\u{301}x");
    }

    #[test]
    fn el_historial_rota_y_la_numeracion_de_las_lineas_no_cambia() {
        let mut backend = ToyBackend::with_history(size(10, 3), 2);
        let mut replies = Vec::new();
        backend.feed(b"l0\r\nl1\r\nl2", &mut replies).unwrap();
        assert_eq!(backend.line_bounds(), LineBounds { first: 0, last: 2 });
        assert_eq!(backend.scrollback_text(LineRange::new(1, 2)), "l1");

        // Cuatro líneas más: salen cuatro por arriba y el historial guarda
        // dos. La línea 3 sigue siendo la misma, antes en pantalla y ahora en
        // el historial.
        backend.feed(b"\r\nl3\r\nl4", &mut replies).unwrap();
        assert_eq!(backend.scrollback_text(LineRange::new(3, 4)), "l3");
        backend.feed(b"\r\nl5\r\nl6", &mut replies).unwrap();
        let frame = backend.snapshot(SnapshotKind::Full).unwrap();
        frame.validate().unwrap();
        assert_eq!(texts(&frame), ["l4", "l5", "l6"]);
        assert_eq!(frame.top_line, 4);
        assert_eq!(frame.lines, LineBounds { first: 2, last: 6 });
        assert_eq!(frame.history_lines(), 2);
        assert_eq!(backend.line_bounds(), frame.lines);
        assert_eq!(backend.scrollback_text(LineRange::new(3, 4)), "l3");
        assert_eq!(backend.scrollback_text(LineRange::new(0, 5)), "l2\nl3\nl4");
        assert_eq!(backend.scrollback_text(LineRange::new(0, 2)), "");
        assert_eq!(backend.scrollback_text(LineRange::new(7, 90)), "");
        assert_eq!(
            backend.scrollback_text(frame.lines.range()),
            "l2\nl3\nl4\nl5\nl6"
        );
    }

    /// Con el historial a la vista: las filas, el cursor y las líneas.
    #[test]
    fn se_mueve_por_el_historial_y_vuelve() {
        let mut backend = fed(4, 3, b"\x1b[31muno\x1b[0m\r\ndos\r\ntres\r\n4\r\n5");
        backend.snapshot(SnapshotKind::Full).unwrap();
        assert_eq!(backend.kept_lines(), LineBounds { first: 0, last: 4 });

        backend.scroll(Scroll::By(-1)).unwrap();
        let frame = backend.snapshot(SnapshotKind::SinceLast).unwrap();
        assert!(!frame.full);
        assert_eq!(texts(&frame), ["dos", "tres", "4"]);
        assert_eq!((frame.top_line, frame.lines_below()), (1, 1));
        assert!(!frame.cursor.visible);
        assert_eq!((frame.cursor.x, frame.cursor.y), (1, 2));

        // La fila 0 de la pantalla es ahora la 1 de lo que se ve.
        backend.feed(b"\x1b[1;1H!", &mut Vec::new()).unwrap();
        let frame = backend.snapshot(SnapshotKind::Full).unwrap();
        assert_eq!(texts(&frame), ["dos", "!res", "4"]);
        assert!(frame.cursor.visible);
        assert_eq!((frame.cursor.x, frame.cursor.y), (1, 1));

        backend.scroll(Scroll::To(0)).unwrap();
        // Una fila del historial se ve con el ancho de ahora.
        backend
            .resize(size(2, 3), CellPixels::new(8, 16).unwrap())
            .unwrap();
        let frame = backend.snapshot(SnapshotKind::Full).unwrap();
        assert_eq!(texts(&frame), ["un", "do", "!r"]);
        assert_eq!(frame.rows[0].cells[0].fg, Color::Indexed(1));

        backend.scroll(Scroll::Bottom).unwrap();
        let frame = backend.snapshot(SnapshotKind::SinceLast).unwrap();
        assert_eq!(texts(&frame), ["!r", "4", "5"]);
        assert_eq!((frame.top_line, frame.lines_below()), (2, 0));
        // Moverse a donde ya se está no cambia ninguna fila.
        backend.scroll(Scroll::By(4)).unwrap();
        let frame = backend.snapshot(SnapshotKind::SinceLast).unwrap();
        assert!(frame.rows.is_empty());
    }

    #[test]
    fn borrar_el_historial_no_vuelve_a_numerar_la_pantalla() {
        let mut backend = fed(4, 2, b"1\r\n2\r\n3\r\n4");
        backend.scroll(Scroll::By(-1)).unwrap();
        // La alternativa no tiene historial que borrar.
        backend
            .feed(b"\x1b[?1049h\x1b[3J\x1b[?1049l", &mut Vec::new())
            .unwrap();
        assert_eq!(backend.line_bounds(), LineBounds { first: 0, last: 3 });
        let frame = backend.snapshot(SnapshotKind::Full).unwrap();
        assert_eq!(
            (texts(&frame), frame.top_line),
            (vec!["2".into(), "3".into()], 1)
        );

        backend.feed(b"\x1b[3J", &mut Vec::new()).unwrap();
        assert_eq!(backend.line_bounds(), LineBounds { first: 2, last: 3 });
        let frame = backend.snapshot(SnapshotKind::Full).unwrap();
        assert_eq!(
            (texts(&frame), frame.top_line),
            (vec!["3".into(), "4".into()], 2)
        );
        assert_eq!(backend.scrollback_text(LineRange::new(0, 9)), "3\n4");
    }

    #[test]
    fn la_pantalla_alternativa_no_toca_la_principal_ni_el_historial() {
        let mut backend = fed(10, 2, b"uno\r\ndos\x1b[?1049h\x1b[Halt\r\n1\r\n2\r\n3");
        let frame = backend.snapshot(SnapshotKind::Full).unwrap();
        frame.validate().unwrap();
        assert!(frame.modes.alt_screen);
        assert_eq!(texts(&frame), ["2", "3"]);
        assert_eq!(frame.top_line, 0);

        backend.feed(b"\x1b[?1049l", &mut Vec::new()).unwrap();
        let frame = backend.snapshot(SnapshotKind::SinceLast).unwrap();
        frame.validate().unwrap();
        assert!(!frame.modes.alt_screen);
        assert_eq!(texts(&frame), ["uno", "dos"]);
        assert_eq!((frame.cursor.x, frame.cursor.y), (3, 1));
    }

    #[test]
    fn da_parciales_con_solo_las_filas_que_cambiaron() {
        let mut backend = fed(10, 3, b"a\r\nb\r\nc");
        let first = backend.snapshot(SnapshotKind::SinceLast).unwrap();
        assert!(first.full, "el primer fotograma es completo");

        backend.feed(b"\x1b[2;2Hx", &mut Vec::new()).unwrap();
        let partial = backend.snapshot(SnapshotKind::SinceLast).unwrap();
        partial.validate().unwrap();
        assert!(!partial.full);
        assert_eq!(partial.rows.len(), 1);
        assert_eq!(partial.rows[0].y, 1);
        assert_eq!(partial.rows[0].text().trim_end(), "bx");

        let nothing = backend.snapshot(SnapshotKind::SinceLast).unwrap();
        assert!(!nothing.full);
        assert!(nothing.rows.is_empty());
    }

    #[test]
    fn contesta_a_las_consultas_y_cuenta_los_eventos() {
        let mut backend = ToyBackend::new(size(20, 4));
        let mut replies = Vec::new();
        backend
            .feed(b"ab\x1b[6n\x1b[c\x07\x1b]7;file://h/x\x07", &mut replies)
            .unwrap();
        assert_eq!(replies, b"\x1b[1;3R\x1b[?62;22c");
        assert_eq!(
            backend.drain_events(),
            [TermEvent::Bell, TermEvent::Cwd("file://h/x".to_owned())]
        );
    }

    #[test]
    fn los_modos_se_ponen_y_se_quitan() {
        let mut backend = fed(
            10,
            2,
            b"\x1b[?1;1004;2004;2026;2027;2031;2048;9001h\x1b[?1002h\x1b[?25l",
        );
        let frame = backend.snapshot(SnapshotKind::Full).unwrap();
        assert_eq!(
            frame.modes,
            Modes {
                app_cursor: true,
                focus_events: true,
                bracketed_paste: true,
                sync_output: true,
                grapheme_cluster: true,
                color_scheme_reports: true,
                in_band_size_reports: true,
                win32_input: true,
                mouse_tracking: MouseTracking::Button,
                ..Modes::default()
            }
        );
        assert!(!frame.cursor.visible);
        // Sin ningún `tick`, el modo 2026 no retiene.
        assert!(!frame.sync_held);
        assert_eq!(backend.next_deadline(), None);

        backend
            .feed(
                b"\x1b[?1;1004;2004;2026;2027;2031;2048;9001l\x1b[?1002l\x1b[?25h",
                &mut Vec::new(),
            )
            .unwrap();
        let frame = backend.snapshot(SnapshotKind::Full).unwrap();
        assert_eq!(frame.modes, Modes::default());
        assert!(frame.cursor.visible);
    }

    #[test]
    fn codifica_lo_justo_de_la_entrada() {
        let mut backend = ToyBackend::new(size(10, 2));
        let mut out = Vec::new();
        let key = |key: Key, text: Option<&str>, action: KeyAction| {
            InputEvent::Key(KeyEvent {
                key,
                mods: Modifiers::NONE,
                consumed_mods: Modifiers::NONE,
                text: text.map(str::to_owned),
                unshifted: None,
                action,
                physical: None,
            })
        };
        backend
            .encode_input(&key(Key::Char('a'), Some("a"), KeyAction::Press), &mut out)
            .unwrap();
        backend
            .encode_input(
                &key(Key::Char('a'), Some("a"), KeyAction::Release),
                &mut out,
            )
            .unwrap();
        backend
            .encode_input(&key(Key::Enter, None, KeyAction::Press), &mut out)
            .unwrap();
        backend
            .encode_input(&InputEvent::Paste("p".to_owned()), &mut out)
            .unwrap();
        backend
            .encode_input(&InputEvent::Focus(true), &mut out)
            .unwrap();
        assert_eq!(out, b"a\rp");

        out.clear();
        backend
            .feed(b"\x1b[?2004h\x1b[?1004h", &mut Vec::new())
            .unwrap();
        backend
            .encode_input(&InputEvent::Paste("p".to_owned()), &mut out)
            .unwrap();
        backend
            .encode_input(&InputEvent::Focus(false), &mut out)
            .unwrap();
        assert_eq!(out, b"\x1b[200~p\x1b[201~\x1b[O");
    }

    #[test]
    fn las_teclas_siguen_la_regla_de_entrada() {
        let enter = |action: KeyAction| {
            InputEvent::Key(KeyEvent {
                key: Key::Enter,
                mods: Modifiers::NONE,
                consumed_mods: Modifiers::NONE,
                text: None,
                unshifted: None,
                action,
                physical: None,
            })
        };
        let encode = |backend: &mut ToyBackend, ev: &InputEvent| {
            let mut out = Vec::new();
            backend.encode_input(ev, &mut out).unwrap();
            out
        };

        // Sin el modo, el formato clásico, que no manda nada al soltar.
        let mut backend = ToyBackend::new(size(10, 2));
        assert_eq!(encode(&mut backend, &enter(KeyAction::Press)), b"\r");
        assert_eq!(encode(&mut backend, &enter(KeyAction::Release)), b"");

        // Con el modo, win32-input-mode, también al soltar; el pegado no
        // cambia.
        backend.feed(b"\x1b[?9001h", &mut Vec::new()).unwrap();
        assert_eq!(
            encode(&mut backend, &enter(KeyAction::Press)),
            b"\x1b[13;28;13;1;0;1_"
        );
        assert_eq!(
            encode(&mut backend, &enter(KeyAction::Release)),
            b"\x1b[13;28;13;0;0;1_"
        );
        assert_eq!(
            encode(&mut backend, &InputEvent::Paste("p".to_owned())),
            b"p"
        );

        // Al quitarlo, otra vez el clásico.
        backend.feed(b"\x1b[?9001l", &mut Vec::new()).unwrap();
        assert_eq!(encode(&mut backend, &enter(KeyAction::Press)), b"\r");

        // Si la configuración no deja win32-input-mode, el clásico aunque el
        // programa lo pida.
        let mut backend = ToyBackend::with_input_config(
            size(10, 2),
            InputConfig {
                kitty_keyboard: true,
                win32_input: false,
            },
        );
        backend.feed(b"\x1b[?9001h", &mut Vec::new()).unwrap();
        assert_eq!(encode(&mut backend, &enter(KeyAction::Press)), b"\r");
        assert_eq!(encode(&mut backend, &enter(KeyAction::Release)), b"");
    }

    /// La retención del modo 2026 con un reloj falso, vista desde dentro: lo
    /// que las reglas del contrato comprueban desde fuera.
    #[test]
    fn la_retencion_del_modo_2026_con_un_reloj_falso() {
        let t0 = Instant::now();
        let at = |ms: u64| t0 + std::time::Duration::from_millis(ms);
        let mut backend = ToyBackend::new(size(10, 3));
        let mut replies = Vec::new();
        backend.tick(at(0));
        backend.feed(b"a", &mut replies).unwrap();
        let frame = backend.snapshot(SnapshotKind::SinceLast).unwrap();
        assert_eq!(texts(&frame), ["a", "", ""]);

        // Se abre: el plazo está a 150 ms de la última hora recibida.
        backend.tick(at(10));
        backend.feed(b"\x1b[?2026hb", &mut replies).unwrap();
        assert_eq!(backend.next_deadline(), Some(at(160)));
        let frame = backend.snapshot(SnapshotKind::SinceLast).unwrap();
        assert!(frame.sync_held && frame.modes.sync_output);
        assert!(frame.rows.is_empty());
        assert_eq!((frame.cursor.x, frame.cursor.y), (1, 0));
        let full = backend.snapshot(SnapshotKind::Full).unwrap();
        assert!(full.full && full.sync_held);
        assert_eq!(texts(&full), ["a", "", ""]);

        // Una hora anterior no cuenta, y otra apertura no la alarga. Las
        // respuestas siguen saliendo.
        backend.tick(at(5));
        backend.feed(b"\x1b[?2026hc\x1b[6n", &mut replies).unwrap();
        assert_eq!(replies, b"\x1b[1;4R");
        assert_eq!(backend.next_deadline(), Some(at(160)));
        backend.tick(at(159));
        assert!(backend.snapshot(SnapshotKind::SinceLast).unwrap().sync_held);

        // Vence con el plazo: sale lo retenido, y el modo sigue puesto.
        backend.tick(at(160));
        assert_eq!(backend.next_deadline(), None);
        let frame = backend.snapshot(SnapshotKind::SinceLast).unwrap();
        assert!(!frame.sync_held && frame.modes.sync_output);
        assert_eq!(texts(&frame), ["abc"]);
        backend.tick(at(170));
        backend.feed(b"d", &mut replies).unwrap();
        assert_eq!(backend.next_deadline(), None);
        assert!(!backend.snapshot(SnapshotKind::SinceLast).unwrap().sync_held);

        // Otra apertura retiene otra vez; cerrar y abrir en el mismo `feed`
        // la deja abierta, contando desde la última hora.
        backend.tick(at(200));
        backend
            .feed(b"\x1b[?2026he\x1b[?2026lf\x1b[?2026hg", &mut replies)
            .unwrap();
        assert_eq!(backend.next_deadline(), Some(at(350)));
        assert!(backend.snapshot(SnapshotKind::SinceLast).unwrap().sync_held);

        // Un `snapshot(Full)` durante la retención trae lo de antes y no da
        // por entregado lo retenido.
        let full = backend.snapshot(SnapshotKind::Full).unwrap();
        assert!(full.full && full.sync_held);
        assert_eq!(texts(&full), ["abcd", "", ""]);

        // Cerrar antes del plazo la quita.
        backend.tick(at(250));
        backend.feed(b"\x1b[?2026l", &mut replies).unwrap();
        assert_eq!(backend.next_deadline(), None);
        let frame = backend.snapshot(SnapshotKind::SinceLast).unwrap();
        assert!(!frame.sync_held && !frame.modes.sync_output);
        assert_eq!(texts(&frame), ["abcdefg"]);

        // Abrir y cerrar en el mismo `feed` no retiene nada.
        backend.tick(at(260));
        backend
            .feed(b"\x1b[?2026h\r\nuno\r\ndos\x1b[?2026l", &mut replies)
            .unwrap();
        assert_eq!(backend.next_deadline(), None);
        let frame = backend.snapshot(SnapshotKind::SinceLast).unwrap();
        assert!(!frame.sync_held);
        assert_eq!(texts(&frame), ["uno", "dos"]);

        // Un cambio al mismo tamaño no la toca; uno a otro tamaño la cierra,
        // y el fotograma sale completo y al día.
        backend.tick(at(300));
        backend.feed(b"\x1b[?2026hh", &mut replies).unwrap();
        backend.resize(size(10, 3), cell_px()).unwrap();
        assert_eq!(backend.next_deadline(), Some(at(450)));
        backend.resize(size(12, 3), cell_px()).unwrap();
        assert_eq!(backend.next_deadline(), None);
        let frame = backend.snapshot(SnapshotKind::SinceLast).unwrap();
        assert!(frame.full && !frame.sync_held);
        assert_eq!(texts(&frame), ["abcdefg", "uno", "dosh"]);
    }

    // Lo que sigue comprueba a mano lo que el contrato solo ve comparando el
    // juguete consigo mismo: si el juguete se equivoca igual con fotogramas y
    // sin ellos, el contrato no lo nota.

    fn cell_px() -> CellPixels {
        CellPixels::new(8, 16).unwrap()
    }

    #[test]
    fn retorno_salto_y_retroceso_anulan_el_ajuste_pendiente() {
        let mut backend = fed(5, 3, b"abcde\rx");
        let frame = backend.snapshot(SnapshotKind::Full).unwrap();
        assert_eq!(texts(&frame), ["xbcde", "", ""]);

        let mut backend = fed(5, 3, b"abcde\nx");
        let frame = backend.snapshot(SnapshotKind::Full).unwrap();
        assert_eq!(texts(&frame), ["abcde", "    x", ""]);

        let mut backend = fed(5, 3, b"abcde\x08x");
        let frame = backend.snapshot(SnapshotKind::Full).unwrap();
        assert_eq!(texts(&frame), ["abcxe", "", ""]);
    }

    #[test]
    fn la_posicion_del_cursor_se_ajusta_a_la_pantalla_y_anula_el_ajuste_pendiente() {
        let mut backend = fed(10, 3, b"\x1b[99;99Hx");
        let frame = backend.snapshot(SnapshotKind::Full).unwrap();
        frame.validate().unwrap();
        assert_eq!(texts(&frame), ["", "", "         x"]);
        assert_eq!((frame.cursor.x, frame.cursor.y), (9, 2));

        let mut backend = fed(5, 3, b"abcde\x1b[1;1Hx");
        let frame = backend.snapshot(SnapshotKind::Full).unwrap();
        assert_eq!(texts(&frame), ["xbcde", "", ""]);
        assert_eq!((frame.cursor.x, frame.cursor.y), (1, 0));
    }

    #[test]
    fn borra_la_fila_desde_el_cursor_hasta_el_cursor_o_entera() {
        for (sequence, expected) in [
            (&b"\x1b[K"[..], "ab"),
            (b"\x1b[0K", "ab"),
            (b"\x1b[1K", "   def"),
            (b"\x1b[2K", ""),
        ] {
            let mut bytes = b"abcdef\x1b[1;3H".to_vec();
            bytes.extend_from_slice(sequence);
            let mut backend = fed(10, 2, &bytes);
            let frame = backend.snapshot(SnapshotKind::Full).unwrap();
            assert_eq!(texts(&frame), [expected, ""], "{sequence:?}");
        }

        // Borrar hasta el final quita la marca de ajuste; borrar el principio,
        // no.
        for (sequence, wrapped) in [(&b"\x1b[K"[..], false), (b"\x1b[1K", true)] {
            let mut bytes = b"abcdefg\x1b[1;3H".to_vec();
            bytes.extend_from_slice(sequence);
            let mut backend = fed(5, 3, &bytes);
            let frame = backend.snapshot(SnapshotKind::Full).unwrap();
            assert_eq!(frame.rows[0].wrapped, wrapped, "{sequence:?}");
        }

        // Borrar media letra ancha borra la otra media.
        let mut backend = fed(10, 2, "世b\x1b[1;2H\x1b[K".as_bytes());
        let frame = backend.snapshot(SnapshotKind::Full).unwrap();
        frame.validate().unwrap();
        assert_eq!(texts(&frame), ["", ""]);
    }

    #[test]
    fn borra_la_pantalla_desde_el_cursor_o_entera() {
        let mut backend = fed(10, 3, b"abc\r\ndef\r\nghi\x1b[2;2H\x1b[J");
        let frame = backend.snapshot(SnapshotKind::Full).unwrap();
        assert_eq!(texts(&frame), ["abc", "d", ""]);

        let mut backend = fed(10, 3, b"abc\r\ndef\r\nghi\x1b[2;2H\x1b[2J");
        let frame = backend.snapshot(SnapshotKind::Full).unwrap();
        assert_eq!(texts(&frame), ["", "", ""]);
        assert_eq!((frame.cursor.x, frame.cursor.y), (1, 1));
    }

    #[test]
    fn el_estilo_se_quita_con_sgr_0_22_y_39() {
        let mut backend = fed(10, 2, b"\x1b[1;31mA\x1b[22mB\x1b[39mC\x1b[1;31mD\x1b[0mE");
        let frame = backend.snapshot(SnapshotKind::Full).unwrap();
        let styles: Vec<(Color, CellAttrs)> = frame.rows[0].cells[..5]
            .iter()
            .map(|cell| (cell.fg, cell.attrs))
            .collect();
        let red = Color::Indexed(1);
        assert_eq!(
            styles,
            [
                (red, CellAttrs::BOLD),
                (red, CellAttrs::NONE),
                (Color::Default, CellAttrs::NONE),
                (red, CellAttrs::BOLD),
                (Color::Default, CellAttrs::NONE),
            ]
        );
    }

    #[test]
    fn un_caracter_ancho_en_una_pantalla_de_una_columna_ocupa_una_celda() {
        let mut backend = fed(1, 2, "世".as_bytes());
        let frame = backend.snapshot(SnapshotKind::Full).unwrap();
        frame.validate().unwrap();
        assert_eq!(texts(&frame), ["世", ""]);
    }

    #[test]
    fn un_caracter_que_se_combina_tras_uno_ancho_va_a_la_celda_ancha() {
        let mut backend = fed(10, 2, "世\u{301}".as_bytes());
        let frame = backend.snapshot(SnapshotKind::Full).unwrap();
        frame.validate().unwrap();
        let row = &frame.rows[0];
        assert_eq!(row.grapheme_of(&row.cells[0]), Some("世\u{301}"));
        assert_eq!(row.grapheme_of(&row.cells[1]), None);
    }

    #[test]
    fn el_titulo_va_al_fotograma_y_a_los_eventos() {
        let mut backend = fed(10, 2, b"\x1b]2;uno\x07\x1b]0;dos\x1b\\x");
        let frame = backend.snapshot(SnapshotKind::Full).unwrap();
        assert_eq!(frame.title, "dos");
        assert_eq!(texts(&frame), ["x", ""]);
        assert_eq!(
            backend.drain_events(),
            [
                TermEvent::Title("uno".to_owned()),
                TermEvent::Title("dos".to_owned())
            ]
        );
    }

    #[test]
    fn la_pantalla_alternativa_se_borra_al_volver_a_entrar() {
        let mut backend = fed(10, 2, b"\x1b[?1049halt\x1b[?1049l\x1b[?1049h");
        let frame = backend.snapshot(SnapshotKind::Full).unwrap();
        assert!(frame.modes.alt_screen);
        assert_eq!(texts(&frame), ["", ""]);
    }

    #[test]
    fn cambiar_el_tamano_ajusta_el_cursor_y_anula_el_ajuste_pendiente() {
        let mut backend = fed(20, 5, b"\x1b[5;20H");
        backend.resize(size(10, 3), cell_px()).unwrap();
        let frame = backend.snapshot(SnapshotKind::Full).unwrap();
        frame.validate().unwrap();
        assert_eq!((frame.cursor.x, frame.cursor.y), (9, 2));

        let mut backend = fed(5, 3, b"abcde");
        backend.resize(size(10, 3), cell_px()).unwrap();
        backend.feed(b"x", &mut Vec::new()).unwrap();
        let frame = backend.snapshot(SnapshotKind::Full).unwrap();
        assert_eq!(texts(&frame), ["abcdx", "", ""]);
    }

    #[test]
    fn un_resize_al_mismo_tamano_no_cambia_nada() {
        let mut backend = fed(10, 3, b"a");
        assert!(backend.snapshot(SnapshotKind::SinceLast).unwrap().full);
        backend.resize(size(10, 3), cell_px()).unwrap();
        let frame = backend.snapshot(SnapshotKind::SinceLast).unwrap();
        assert!(!frame.full);
        assert!(frame.rows.is_empty());
    }

    #[test]
    fn recuerda_el_tema_que_se_le_dice() {
        let mut backend = ToyBackend::new(size(10, 2));
        assert_eq!(backend.color_scheme(), ColorScheme::Dark);
        backend.set_color_scheme(ColorScheme::Light).unwrap();
        assert_eq!(backend.color_scheme(), ColorScheme::Light);
    }

    fn colors() -> TerminalColors {
        TerminalColors {
            foreground: Rgb::new(0xd4, 0xd5, 0xd6),
            background: Rgb::new(0x1a, 0x1b, 0x1c),
            cursor: Rgb::new(0x07, 0x08, 0x09),
            palette: Palette::xterm([Rgb::new(0x40, 0x41, 0x42); 16]),
        }
    }

    /// Lo que contesta a `bytes`, como texto.
    fn answer(backend: &mut ToyBackend, bytes: &[u8]) -> String {
        let mut replies = Vec::new();
        backend.feed(bytes, &mut replies).unwrap();
        String::from_utf8(replies).unwrap()
    }

    #[test]
    fn contesta_a_las_consultas_de_color_cuando_se_le_dan_los_colores() {
        let mut backend = ToyBackend::new(size(10, 2));
        let queries = b"\x1b]10;?\x07\x1b]11;?\x1b\\\x1b]12;?\x07\x1b]4;1;?\x07\x1b]4;196;?\x07";
        // Sin colores no contesta, ni aunque el programa haya cambiado uno.
        assert_eq!(answer(&mut backend, queries), "");
        assert_eq!(
            answer(&mut backend, b"\x1b]11;#ffffff\x07\x1b]11;?\x07"),
            ""
        );
        assert_eq!(answer(&mut backend, b"\x1b]111\x07"), "");

        backend.set_default_colors(&colors()).unwrap();
        assert_eq!(
            answer(&mut backend, queries),
            concat!(
                "\x1b]10;rgb:d4d4/d5d5/d6d6\x07",
                "\x1b]11;rgb:1a1a/1b1b/1c1c\x1b\\",
                "\x1b]12;rgb:0707/0808/0909\x07",
                "\x1b]4;1;rgb:4040/4141/4242\x07",
                "\x1b]4;196;rgb:ffff/0000/0000\x07",
            )
        );
        // Un índice que no existe no tiene color.
        assert_eq!(answer(&mut backend, b"\x1b]4;256;?\x07\x1b]4;?\x07"), "");
    }

    #[test]
    fn el_programa_cambia_los_colores_y_los_devuelve() {
        let mut backend = ToyBackend::new(size(10, 2));
        backend.set_default_colors(&colors()).unwrap();
        let background = b"\x1b]11;?\x07";
        let given = "\x1b]11;rgb:1a1a/1b1b/1c1c\x07";
        // Las formas que no entiende no cambian nada.
        for unknown in [
            "red",
            "",
            "#fff",
            "#gggggg",
            "#ffffffff",
            "rgb:f/f/f",
            "rgb:ff/ff",
            "rgb:ff/ff/ff/ff",
            "rgb:ffff/ffff/ffff",
            "rgb:gg/ff/ff",
        ] {
            let change = format!("\x1b]11;{unknown}\x07");
            assert_eq!(answer(&mut backend, change.as_bytes()), "", "{unknown}");
            assert_eq!(answer(&mut backend, background), given, "{unknown}");
        }
        for (change, expected) in [
            ("#FEdc12", "\x1b]11;rgb:fefe/dcdc/1212\x07"),
            ("rgb:0A/bc/9d", "\x1b]11;rgb:0a0a/bcbc/9d9d\x07"),
        ] {
            let change = format!("\x1b]11;{change}\x07");
            assert_eq!(answer(&mut backend, change.as_bytes()), "");
            assert_eq!(answer(&mut backend, background), expected);
        }
        assert_eq!(answer(&mut backend, b"\x1b]111\x1b\\"), "");
        assert_eq!(answer(&mut backend, background), given);

        // `OSC 104` con varios índices devuelve solo esos.
        let palette = b"\x1b]4;1;?\x07\x1b]4;2;?\x07\x1b]4;3;?\x07";
        assert_eq!(
            answer(
                &mut backend,
                b"\x1b]4;1;#010101\x07\x1b]4;2;#020202\x07\x1b]4;3;#030303\x07\x1b]104;1;3\x07"
            ),
            ""
        );
        assert_eq!(
            answer(&mut backend, palette),
            concat!(
                "\x1b]4;1;rgb:4040/4141/4242\x07",
                "\x1b]4;2;rgb:0202/0202/0202\x07",
                "\x1b]4;3;rgb:4040/4141/4242\x07",
            )
        );
    }

    /// `ESC c` solo reinicia los colores: la pantalla, el cursor y los modos
    /// se quedan como estaban. Es un juguete.
    #[test]
    fn el_reinicio_completo_solo_devuelve_los_colores() {
        let mut backend = fed(10, 2, b"hola\x1b[?25l\x1b]10;#ffffff\x07");
        backend.set_default_colors(&colors()).unwrap();
        let before = backend.snapshot(SnapshotKind::Full).unwrap();
        assert_eq!(texts(&before), ["hola", ""]);
        assert_eq!(
            answer(&mut backend, b"\x1bc\x1b]10;?\x07"),
            "\x1b]10;rgb:d4d4/d5d5/d6d6\x07"
        );
        let after = backend.snapshot(SnapshotKind::Full).unwrap();
        assert_eq!(after, before);
    }
}
