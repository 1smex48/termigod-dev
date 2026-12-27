//! El trait [`TerminalBackend`]: lo que Termigod le pide a un núcleo de
//! terminal.

use std::time::Instant;

use serde::{Deserialize, Serialize};
use tg_types::GridSize;

use crate::{
    CellPixels, Error, Frame, InputEvent, LineBounds, LineRange, Result, Scroll, TermEvent,
    TerminalColors, TextSpan,
};

/// Un núcleo de terminal: recibe los bytes del programa, lleva la pantalla y
/// el historial, y codifica la entrada del usuario.
///
/// Su forma la aprobó la nota de decisión 0004 («Decisiones (2026-12-17)»,
/// punto 8). La 0007 le añadió [`set_default_colors`](Self::set_default_colors),
/// y otra decisión de la 0004 («Decisiones (2026-12-25), paquete P22, cambio
/// previo»), [`scroll`](Self::scroll). **Cambiarla exige otra nota de
/// decisión.**
///
/// No es `Send` a propósito: un hilo es su dueño. Cada backend se construye
/// con [`TerminalOptions`](crate::TerminalOptions); el trait no las ve. Se
/// puede usar como `Box<dyn TerminalBackend>`.
///
/// # Contrato común
///
/// Todo backend cumple estas reglas, que no se ven en las firmas:
///
/// - **Las respuestas salen en `replies` desde el primer byte.** Ver
///   [`feed`](Self::feed).
/// - **`snapshot` refleja todo lo alimentado.** Ver
///   [`snapshot`](Self::snapshot).
/// - **La retención de la salida sincronizada (modo 2026) no entrega filas
///   nuevas.** Ver [`snapshot`](Self::snapshot).
/// - **`tick` vence la retención de la salida sincronizada a los 150 ms.**
///   Ver [`next_deadline`](Self::next_deadline) y [`tick`](Self::tick).
/// - **Las consultas de color contestan con los colores que se le dieron.**
///   Ver [`set_default_colors`](Self::set_default_colors).
/// - **Moverse por el historial solo cambia lo que se ve.** Ver
///   [`scroll`](Self::scroll).
///
/// Las seis se comprueban con las funciones del módulo `contract`, que
/// está tras la feature `contract`: cada backend las llama desde sus tests.
///
/// # La regla de entrada
///
/// Cada backend aplica en [`encode_input`](Self::encode_input) la regla de
/// [`key_encoding`](crate::key_encoding) con la [`InputConfig`](crate::InputConfig)
/// que recibe al construirse, junto a sus
/// [`TerminalOptions`](crate::TerminalOptions), y con los modos que tiene
/// puestos en ese momento.
pub trait TerminalBackend {
    /// Da al núcleo bytes que escribió el programa.
    ///
    /// Las respuestas al programa (posición del cursor, atributos del
    /// dispositivo, estado de un modo) salen en `replies` desde el primer
    /// byte, y quien llama las escribe en el PTY en cuanto `feed` vuelve.
    /// En concreto:
    ///
    /// - La respuesta a una consulta está en `replies` cuando vuelve el
    ///   `feed` que recibió el último byte de esa consulta: no espera a otro
    ///   `feed`, ni a un `snapshot`, ni a que exista una vista.
    /// - Vale desde el primer `feed` de un backend recién creado.
    /// - Se añade al final de `replies`: lo que ya hubiera no se toca.
    /// - Las respuestas van en el orden de sus consultas, y cada una con el
    ///   estado del terminal en el momento de su consulta.
    /// - Nada de esto depende de los fotogramas ni del tamaño: la consulta
    ///   que llega después de un `snapshot` o de un
    ///   [`resize`](Self::resize) se contesta igual, en su `feed` y con el
    ///   estado de ese momento, no con el del último fotograma.
    /// - En `replies` solo salen respuestas a lo que traen los bytes de ese
    ///   `feed`: nada que se quedara pendiente de un `feed`, de un `resize`
    ///   o de un `snapshot` anterior.
    ///
    /// Los bytes pueden llegar cortados por cualquier sitio, también en
    /// mitad de una secuencia de escape o de un carácter: el resultado es el
    /// mismo que si llegaran juntos.
    fn feed(&mut self, bytes: &[u8], replies: &mut Vec<u8>) -> Result<()>;

    /// Cambia el tamaño de la rejilla. `cell_px` es el tamaño de una celda
    /// en píxeles, que el núcleo usa para contestar a las consultas de
    /// tamaño.
    ///
    /// El fotograma siguiente a un cambio de tamaño sale completo, tanto si
    /// la rejilla crece como si encoge, aunque entre medias haya habido otros
    /// `feed`. Si otro `resize` la devuelve al tamaño del fotograma anterior,
    /// el siguiente puede salir parcial, y entonces trae todas las filas que
    /// cambiaron por el camino, también las que se borraron al encoger. Un
    /// `resize` con el tamaño que ya había no cambia nada: el fotograma
    /// siguiente trae lo que cambió desde el anterior, como si no se hubiera
    /// llamado.
    ///
    /// No escribe nada al programa: no tiene por dónde. El aviso de tamaño
    /// que el programa pide con el modo 2048 lo escribe en el PTY quien
    /// llama, con los bytes de
    /// [`in_band_size_report`](crate::in_band_size_report) y solo si
    /// [`Modes::in_band_size_reports`](crate::Modes::in_band_size_reports)
    /// está puesto; el modo se lee en el fotograma siguiente al cambio de
    /// tamaño. Si el núcleo escribe ese aviso por su cuenta durante el
    /// cambio de tamaño, el backend lo descarta: no sale más tarde por
    /// `replies`.
    ///
    /// Otra cosa es el aviso que el núcleo escribe cuando un `feed` enciende
    /// el modo 2048: es respuesta a los bytes de ese `feed` y, si sale, sale
    /// por `replies` en ese mismo `feed`. Antes del primer `resize` el
    /// backend no sabe cuánto mide una celda en píxeles; si lo recibe al
    /// crearse o si hasta entonces no contesta lo decide cada backend (nota
    /// 0004, «Decisiones (2026-12-19), paquete P7», punto 13).
    fn resize(&mut self, size: GridSize, cell_px: CellPixels) -> Result<()>;

    /// Devuelve un fotograma: completo, o con lo cambiado desde el último
    /// `snapshot`.
    ///
    /// Trae la pantalla o, si se ha movido con [`scroll`](Self::scroll), las
    /// filas del historial que tocan.
    ///
    /// Refleja todo lo alimentado: lo que se ve depende solo de los bytes
    /// que recibió `feed`, de los cambios de tamaño y de los movimientos por
    /// el historial, no de cuándo ni cuántas veces se pidió un fotograma por
    /// el camino, ni de las llamadas que no escriben en la pantalla
    /// (`drain_events`, `line_bounds`, `scrollback_text`, `text`,
    /// `encode_input`).
    /// Un backend al que se le leen fotogramas entre trozo y trozo da lo
    /// mismo que uno nuevo al que se le dan todos los bytes de una vez.
    ///
    /// - Con [`SnapshotKind::Full`], el fotograma trae todas las filas.
    /// - Con [`SnapshotKind::SinceLast`], trae al menos las filas que
    ///   cambiaron desde el `snapshot` anterior, del tipo que fuera y con
    ///   los `feed` que haya habido entre los dos: aplicado sobre lo
    ///   anterior con [`Frame::apply`], da lo mismo que uno completo. Una
    ///   fila cambia también cuando solo cambia el estilo de una celda, y
    ///   cuando tras moverse por el historial le toca otra línea. El
    ///   backend puede dar uno completo aunque se pida `SinceLast`, y lo da
    ///   siempre la primera vez y cuando, tras un [`resize`](Self::resize),
    ///   el tamaño ya no es el del fotograma anterior.
    /// - El fotograma cumple las invariantes de [`Frame`].
    ///
    /// # La retención de la salida sincronizada
    ///
    /// El programa abre una retención con `ESC [ ? 2026 h` y la cierra con
    /// `ESC [ ? 2026 l`. Mientras dura, y no ha vencido (ver
    /// [`next_deadline`](Self::next_deadline)), el fotograma no entrega
    /// filas nuevas: lo que pinta es lo del último fotograma entregado
    /// (filas, cursor con su posición y si se ve, título y líneas), con
    /// [`sync_held`](Frame::sync_held) puesto y los modos al día, el 2026
    /// incluido. Con `SinceLast` no trae filas; con `Full` trae las del
    /// último fotograma entregado. Lo que cambia durante la retención no se
    /// pierde: sale en el primer fotograma después de que se cierre o
    /// venza, aunque entre medias se haya pedido un `Full`.
    ///
    /// - Si toca un fotograma completo porque no hay uno anterior de este
    ///   tamaño (el primero, o el que sigue a un cambio de tamaño), sale
    ///   completo y al día, porque no hay nada que repetir, y con
    ///   `sync_held` si la retención sigue abierta.
    /// - Un `feed` que abre una retención y la cierra no retiene nada: es
    ///   como los programas usan el modo 2026, una actualización entera por
    ///   escritura. Uno que cierra una retención y abre otra deja abierta la
    ///   segunda: cuenta lo último.
    /// - Un [`resize`](Self::resize) que cambia el tamaño cierra la
    ///   retención, como hace libghostty; uno al mismo tamaño no la toca. Si
    ///   el modo 2026 sigue puesto tras el cambio de tamaño lo decide cada
    ///   núcleo, y el siguiente `ESC [ ? 2026 h` abre otra igual.
    /// - Las respuestas no se retienen: salen en su `feed`, como dice
    ///   [`feed`](Self::feed), con el cursor de ese momento y no el del
    ///   fotograma. [`line_bounds`](Self::line_bounds),
    ///   [`scrollback_text`](Self::scrollback_text) y [`text`](Self::text)
    ///   tampoco: dicen lo de ahora, aunque el fotograma diga lo de antes.
    /// - Un movimiento por el historial ([`scroll`](Self::scroll)) sí espera:
    ///   se ve en el primer fotograma después de que se cierre o venza.
    fn snapshot(&mut self, kind: SnapshotKind) -> Result<Frame>;

    /// Mueve por el historial lo que se ve: las filas que traen los
    /// fotogramas siguientes, con sus estilos, sus grafemas y sus enlaces.
    ///
    /// La posición la lleva el backend y es una por terminal, como la
    /// pantalla. Solo cambia lo que dice [`snapshot`](Self::snapshot): ni
    /// las líneas que se conservan, ni [`scrollback_text`](Self::scrollback_text)
    /// ni [`text`](Self::text), ni lo que se contesta al programa (el cursor de
    /// `CSI 6 n` es el de la pantalla), y el programa no se entera.
    ///
    /// # Dónde acaba
    ///
    /// Donde dice [`Scroll::target`]: entre la línea más antigua que se
    /// conserva y la pantalla. Pedir más no es un error. Sin historial no hay
    /// a dónde moverse, y se sigue viendo la pantalla.
    ///
    /// # Lo que se ve
    ///
    /// Con la línea `L` arriba, el fotograma siguiente trae las líneas desde
    /// la `L`, una por fila; [`Frame::top_line`] es `L`, y
    /// [`Frame::lines_below`], cuántas quedan por debajo. El cursor va con su
    /// línea: si se ve, está en su fila; si no, no es visible
    /// ([`Cursor::visible`](crate::Cursor::visible) a `false`) y se da en la
    /// fila de abajo, en su columna. Los modos, el título y las líneas
    /// conservadas son los del terminal.
    ///
    /// # Lo que pasa después
    ///
    /// Con la pantalla a la vista ([`Scroll::Bottom`], o haber llegado a
    /// ella), lo que se ve la sigue, como siempre. Con el historial a la
    /// vista:
    ///
    /// - **Llega más salida.** No se mueve nada: se sigue viendo la misma
    ///   línea arriba, y [`Frame::lines`] cuenta las nuevas. Lo que el
    ///   programa cambie en las filas de la pantalla que se ven sale en el
    ///   fotograma.
    /// - **El historial suelta la línea de arriba.** Se ve desde la más
    ///   antigua que queda.
    /// - **El historial se borra**, con `CSI 3 J` o con el reinicio completo
    ///   de los núcleos que lo borran con él. Se vuelve a ver la pantalla, y
    ///   lo que se ve la sigue desde ese momento.
    /// - **Cambia el tamaño.** Se conserva la línea de arriba, también si
    ///   cambian las columnas y su número es otro: la línea que empieza ahí
    ///   sigue ahí. Si al crecer en filas esa línea ya está en la pantalla, se
    ///   ve la pantalla.
    /// - **Se entra en la pantalla alternativa.** No tiene historial: se ve
    ///   entera, y [`Scroll::To`] y [`Scroll::By`] no hacen nada. Al salir se
    ///   vuelve a donde se estaba, salvo que por medio se haya pedido
    ///   [`Scroll::Bottom`], que vale para las dos.
    ///
    /// Que escribir devuelva a la pantalla no lo hace el backend: lo hace
    /// quien le da la entrada, que es quien sabe si es una tecla.
    ///
    /// # La implementación por defecto
    ///
    /// Devuelve un error, para que un backend que no la implemente lo diga a
    /// la primera, en vez de dejar la rueda sin hacer nada. No cumple la
    /// sexta regla del contrato: todo backend que se use en la app escribe la
    /// suya.
    fn scroll(&mut self, _to: Scroll) -> Result<()> {
        Err(Error::new(
            "mover la pantalla por el historial",
            "este backend no lo admite",
        ))
    }

    /// Convierte un evento de entrada en los bytes que espera el programa,
    /// según los modos que tenga puestos, y los añade al final de `out`.
    ///
    /// Las teclas siguen la regla de entrada
    /// ([`key_encoding`](crate::key_encoding)), con los modos de ese
    /// momento: con el teclado kitty, el codificador del núcleo; con
    /// win32-input-mode, [`encode_win32_key`](crate::encode_win32_key); y si
    /// no, el formato clásico del núcleo, sin el teclado kitty aunque el
    /// programa lo pida. El pegado, el foco y el ratón no dependen de la
    /// regla.
    ///
    /// Un evento que el programa no pidió (el foco sin `?1004`, el ratón sin
    /// ningún modo de ratón) no añade nada, y no es un error.
    fn encode_input(&mut self, ev: &InputEvent, out: &mut Vec<u8>) -> Result<()>;

    /// Entrega los eventos acumulados desde la última llamada, en orden, y
    /// los olvida: título, directorio, avisos, estado del programa (OSC
    /// 7501), marcas de prompt (OSC 133) y campana.
    ///
    /// No lleva respuestas al PTY: esas salen por `replies`, en
    /// [`feed`](Self::feed).
    fn drain_events(&mut self) -> Vec<TermEvent>;

    /// Cuándo vence la retención de salida sincronizada (modo 2026) que
    /// está abierta. `None` si no hay ninguna.
    ///
    /// Quien lleva el backend llama a [`tick`](Self::tick) cuando llega ese
    /// momento.
    ///
    /// # Desde cuándo cuenta el plazo
    ///
    /// Una retención dura 150 ms ([`SYNC_HOLD_TIMEOUT`](crate::SYNC_HOLD_TIMEOUT))
    /// desde **la última hora que recibió [`tick`](Self::tick)** antes de
    /// abrirse. Por eso quien lleva el backend le da la hora con `tick(now)`
    /// antes de cada `feed`, además de cuando llega el plazo. Cada backend
    /// lleva la cuenta con [`SyncHold`](crate::SyncHold).
    ///
    /// - **Sin ningún `tick`, no hay retención:** un backend que no ha
    ///   recibido nunca la hora no retiene, `next_deadline` da `None` y el
    ///   fotograma sale al día, sin `sync_held`, aunque el programa abra una.
    ///   Es el fallo seguro: sin hora no se puede saber cuándo vence, y una
    ///   retención que no vence dejaría la pantalla parada. El modo 2026 sí
    ///   se pone.
    /// - Otro `ESC [ ? 2026 h` con la retención abierta no la alarga.
    /// - Al cerrarse con `ESC [ ? 2026 l`, o con un cambio de tamaño, vuelve
    ///   a dar `None`.
    fn next_deadline(&self) -> Option<Instant>;

    /// Dice al backend qué hora es. Si la retención abierta ya venció, deja
    /// de respetarla.
    ///
    /// La hora se le da desde fuera para que un test pueda moverla. Sirve
    /// también para saber cuándo empieza una retención (ver
    /// [`next_deadline`](Self::next_deadline)), y por eso se llama antes de
    /// cada `feed`.
    ///
    /// - Con la hora del plazo o una posterior, la retención vence:
    ///   `next_deadline` da `None`, y el fotograma siguiente trae todo lo que
    ///   cambió durante la retención, sin `sync_held`. Vencer no cambia nada
    ///   para el programa: no se le escribe nada, y el modo 2026 sigue
    ///   puesto. Lo que llega después no se retiene hasta el siguiente
    ///   `ESC [ ? 2026 h`, que abre otra.
    /// - Una hora anterior a la última que recibió no cuenta: el reloj del
    ///   backend no va hacia atrás.
    fn tick(&mut self, now: Instant);

    /// Dice al núcleo si el tema de la app es claro u oscuro, para el modo
    /// 2031. Desde entonces, eso es lo que el núcleo contesta al programa que
    /// lo pregunte (`CSI ? 996 n`), por `replies`.
    ///
    /// No escribe nada al programa: no tiene por dónde. El aviso del cambio,
    /// que el programa pide con el modo 2031, lo escribe en el PTY quien
    /// llama, con los bytes de [`ColorScheme::report`] y solo si
    /// [`Modes::color_scheme_reports`](crate::Modes::color_scheme_reports)
    /// está puesto.
    fn set_color_scheme(&mut self, scheme: ColorScheme) -> Result<()>;

    /// Dice al núcleo cuáles son los colores por defecto del terminal, los
    /// del tema de la app: texto, fondo, cursor y la paleta de 256. Desde la
    /// llamada, las consultas de color del programa (`OSC 4`, `10`, `11` y
    /// `12` con `?`) contestan con ellos, salvo los que haya cambiado el
    /// programa.
    ///
    /// Quien lleva el backend la llama justo después de crearlo, antes del
    /// primer [`feed`](Self::feed), y otra vez en cada cambio de tema. En un
    /// cambio de tema el orden es: esta llamada,
    /// [`set_color_scheme`](Self::set_color_scheme) y, solo después, el aviso
    /// del modo 2031 ([`ColorScheme::report`]), si el programa lo pidió. Así,
    /// un programa que pregunte por el fondo al recibir el aviso lee ya el
    /// nuevo.
    ///
    /// No escribe nada al programa, tampoco ese aviso, ni cambia ningún
    /// fotograma: una celda sigue diciendo qué color pidió el programa
    /// ([`Color`](crate::Color)), y la vista pone el RGB con la paleta de su
    /// tema. Lo que el programa cambie con las secuencias de abajo tampoco se
    /// pinta: se contesta a sus consultas y nada más (un límite conocido,
    /// nota 0007, «Lo que queda abierto», punto 1).
    ///
    /// # Las reglas
    ///
    /// - **Consultas.** `OSC 10 ; ?` (texto), `OSC 11 ; ?` (fondo),
    ///   `OSC 12 ; ?` (cursor) y `OSC 4 ; n ; ?` (la paleta, con `n` de 0 a
    ///   255) contestan con el color en vigor en el momento de la consulta:
    ///   el que puso el programa, si lo cambió, y si no, el último que se dio
    ///   aquí. Un cambio que llega detrás en el mismo `feed` no cuenta para
    ///   ella. La respuesta es `OSC 10 ; rgb:rrrr/gggg/bbbb`, con cada byte
    ///   repetido y en minúsculas, y `OSC 4 ; n ; rgb:rrrr/gggg/bbbb` para la
    ///   paleta; termina como terminó la consulta, con BEL o con `ESC \`, y
    ///   sale por `replies` en su `feed`, como las demás.
    /// - **El cambio en marcha.** Cambia los colores por defecto en el acto:
    ///   la consulta siguiente contesta ya con los nuevos. Lo que cambió el
    ///   programa se conserva, y se sigue contestando con ello hasta que lo
    ///   quite un reinicio. Una consulta que llegó a medias en el `feed`
    ///   anterior no se pierde: contesta con los nuevos.
    /// - **Los cambios del programa.** `OSC 10`, `11`, `12` y
    ///   `OSC 4 ; n ; color` cambian el color en vigor, y las consultas
    ///   contestan con él. Es un cambio del programa aunque el valor sea el
    ///   mismo que el color por defecto: también se conserva. Las formas que
    ///   todo backend entiende son `#rrggbb` y `rgb:rr/gg/bb`; las demás
    ///   quedan a cada núcleo.
    /// - **Los reinicios.** `OSC 110`, `111` y `112` devuelven el texto, el
    ///   fondo y el cursor a los colores por defecto de ese momento, no a los
    ///   primeros que se dieron ni a los de serie del núcleo. `OSC 104 ; n`
    ///   devuelve los índices que nombra, y `OSC 104` sin índices, la paleta
    ///   entera.
    /// - **`ESC c`.** El reinicio completo devuelve los cuatro (paleta,
    ///   texto, fondo y cursor) a los colores por defecto de ese momento. Lo
    ///   que el programa cambie después, también en el mismo `feed`, se
    ///   conserva, y lo que pregunte después se contesta ya con ellos.
    /// - Nada de esto depende del tamaño: un [`resize`](Self::resize) no toca
    ///   ni los colores que se dieron ni los que cambió el programa.
    ///
    /// No se fija qué hace el reinicio suave (`CSI ! p`), ni qué contesta un
    /// backend antes de la primera llamada, ni la consulta de colores de
    /// kitty (`OSC 21`).
    ///
    /// # La implementación por defecto
    ///
    /// Devuelve un error, para que un backend que no la implemente lo diga a
    /// la primera, en vez de contestar luego con otros colores sin que nadie
    /// lo note. No cumple la quinta regla del contrato: todo backend que se
    /// use en la app escribe la suya.
    fn set_default_colors(&mut self, _colors: &TerminalColors) -> Result<()> {
        Err(Error::new(
            "poner los colores por defecto",
            "este backend no los admite",
        ))
    }

    /// Primera y última línea que conserva el terminal, con la numeración
    /// absoluta que explica [`LineBounds`].
    fn line_bounds(&self) -> LineBounds;

    /// El texto de las líneas de `range`, que usa la numeración absoluta de
    /// [`LineBounds`], estable al rotar el historial.
    ///
    /// Es texto sin estilos, de la línea más antigua a la más reciente, con
    /// un `\n` entre líneas. De `range` solo cuenta lo que cae dentro de
    /// [`line_bounds`](Self::line_bounds); si no queda nada, el texto está
    /// vacío.
    ///
    /// Los detalles del texto (los espacios del final de cada línea y las
    /// filas que el ajuste automático partió) los fija el corpus común de
    /// los backends, no este trait.
    fn scrollback_text(&self, range: LineRange) -> String;

    /// El texto que hay entre dos celdas, las dos incluidas: lo que se copia
    /// al seleccionar con el ratón.
    ///
    /// Es como [`scrollback_text`](Self::scrollback_text) (sin estilos, con la
    /// misma numeración y la misma forma de tratar los espacios del final), pero
    /// de la primera línea y de la última solo sale lo suyo:
    ///
    /// - Entre una línea y la siguiente va un `\n`, menos si es la misma, que
    ///   el ajuste automático partió: esas salen seguidas.
    /// - Un carácter que ocupa dos columnas sale entero y una sola vez, aunque
    ///   de él solo se pida una, la que sea. Si no cupo al final de una fila y
    ///   pasó a la siguiente, sale con la siguiente.
    /// - De lo que se pide solo cuenta lo que dice [`TextSpan::clamp_to`]. Si
    ///   no queda nada, el texto está vacío.
    /// - En la pantalla alternativa sale lo que hay en ella, con los números
    ///   de línea de sus fotogramas.
    ///
    /// Leer no cambia nada: ni lo que se ve, ni lo que trae el fotograma
    /// siguiente. Un cambio de columnas sí cambia los números de las líneas:
    /// quien guarde dos celdas las da por caducadas.
    ///
    /// # La implementación por defecto
    ///
    /// Devuelve un error, para que un backend que no la implemente lo diga a
    /// la primera, en vez de copiar un texto vacío. No cumple la séptima regla
    /// del contrato: todo backend que se use en la app escribe la suya.
    fn text(&self, _span: TextSpan) -> Result<String> {
        Err(Error::new(
            "leer el texto entre dos celdas",
            "este backend no lo admite",
        ))
    }
}

/// Qué fotograma se le pide a [`TerminalBackend::snapshot`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SnapshotKind {
    /// Completo: todas las filas de la pantalla.
    Full,
    /// Lo cambiado desde el último `snapshot`.
    ///
    /// «El último» es el último que se le pidió al backend, lo pidiera quien
    /// lo pidiera. Si hay más de un consumidor, la cuenta de lo que le falta
    /// a cada uno se lleva por encima del backend.
    SinceLast,
}

/// Si el tema de la app es claro u oscuro.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ColorScheme {
    /// Tema claro.
    Light,
    /// Tema oscuro.
    Dark,
}

impl ColorScheme {
    /// Los bytes con los que se avisa al programa de que el tema es este:
    /// `CSI ? 997 ; 1 n` para el oscuro y `CSI ? 997 ; 2 n` para el claro.
    ///
    /// Son los mismos con los que un núcleo contesta a `CSI ? 996 n`. Quien
    /// cambia el tema los escribe en el PTY después de
    /// [`TerminalBackend::set_default_colors`] y de
    /// [`TerminalBackend::set_color_scheme`], y solo si el programa pidió el
    /// aviso con el modo 2031
    /// ([`Modes::color_scheme_reports`](crate::Modes::color_scheme_reports)).
    pub const fn report(self) -> &'static [u8] {
        match self {
            Self::Light => b"\x1b[?997;2n",
            Self::Dark => b"\x1b[?997;1n",
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;
    use crate::toy::ToyBackend;
    use crate::{Key, KeyAction, KeyEvent, Modifiers, Palette, Rgb, in_band_size_report};

    fn size(cols: u16, rows: u16) -> GridSize {
        GridSize::new(cols, rows).unwrap()
    }

    /// El aviso de tamaño del modo 2048 no sale del backend. Quien llama a
    /// `resize` mira el modo en el fotograma siguiente, que sale completo y
    /// con los modos al día, y escribe él los bytes en el PTY.
    #[test]
    fn el_aviso_de_tamano_lo_escribe_quien_llama_a_resize() {
        let mut backend: Box<dyn TerminalBackend> = Box::new(ToyBackend::new(size(80, 24)));
        let cell = CellPixels::new(8, 16).unwrap();
        let mut to_pty = Vec::new();

        // El programa no lo ha pedido: no hay nada que escribir.
        backend.resize(size(90, 30), cell).unwrap();
        let frame = backend.snapshot(SnapshotKind::SinceLast).unwrap();
        assert!(frame.full);
        assert!(!frame.modes.in_band_size_reports);

        // Lo pide, sin que se lea ningún fotograma después. El que sigue al
        // `resize` ya lo dice.
        backend.feed(b"\x1b[?2048h", &mut to_pty).unwrap();
        backend.resize(size(100, 30), cell).unwrap();
        assert_eq!(to_pty, b"", "`resize` no escribe nada al programa");
        let frame = backend.snapshot(SnapshotKind::SinceLast).unwrap();
        assert!(frame.full);
        assert!(frame.modes.in_band_size_reports);
        to_pty.extend_from_slice(&in_band_size_report(frame.size, cell));
        assert_eq!(to_pty, b"\x1b[48;30;100;480;800t");

        // Y el backend no lo manda por su cuenta más tarde.
        backend.feed(b"x\x1b[6n", &mut to_pty).unwrap();
        assert_eq!(to_pty, b"\x1b[48;30;100;480;800t\x1b[1;2R");
    }

    /// Cómo lleva la hora quien lleva un backend: `tick(now)` antes de cada
    /// `feed`, y otra vez cuando llega `next_deadline`. Con un reloj falso.
    #[test]
    fn quien_lleva_el_backend_le_da_la_hora_antes_de_cada_feed() {
        let mut backend: Box<dyn TerminalBackend> = Box::new(ToyBackend::new(size(20, 4)));
        let t0 = Instant::now();
        let mut clock = t0;
        let mut replies = Vec::new();
        let mut feed = |backend: &mut Box<dyn TerminalBackend>, now: Instant, bytes: &[u8]| {
            backend.tick(now);
            backend.feed(bytes, &mut replies).unwrap();
        };

        feed(&mut backend, clock, b"antes");
        assert_eq!(
            backend
                .snapshot(SnapshotKind::SinceLast)
                .unwrap()
                .rows
                .len(),
            4
        );

        // El programa abre una retención 30 ms después.
        clock += Duration::from_millis(30);
        feed(&mut backend, clock, b"\x1b[?2026h\r\ndurante");
        let deadline = backend.next_deadline().unwrap();
        assert_eq!(deadline, t0 + Duration::from_millis(180));
        let frame = backend.snapshot(SnapshotKind::SinceLast).unwrap();
        assert!(frame.sync_held && frame.rows.is_empty());

        // Nada más llega del programa: al llegar el plazo se le da la hora.
        clock = deadline;
        backend.tick(clock);
        assert_eq!(backend.next_deadline(), None);
        let frame = backend.snapshot(SnapshotKind::SinceLast).unwrap();
        assert!(!frame.sync_held);
        assert_eq!(frame.rows[0].text().trim_end(), "durante");
    }

    /// El trait se puede usar tras un puntero, sin saber qué backend hay
    /// detrás, y por ahí se llega a sus doce métodos.
    #[test]
    fn se_usa_como_objeto_tras_un_box() {
        let mut backend: Box<dyn TerminalBackend> = Box::new(ToyBackend::new(size(20, 4)));

        let mut replies = Vec::new();
        backend.feed(b"hola\x1b[6n", &mut replies).unwrap();
        assert_eq!(replies, b"\x1b[1;5R");

        let frame = backend.snapshot(SnapshotKind::Full).unwrap();
        assert_eq!(frame.rows[0].text().trim_end(), "hola");
        assert!(
            backend
                .snapshot(SnapshotKind::SinceLast)
                .unwrap()
                .rows
                .is_empty()
        );

        backend
            .resize(size(30, 6), CellPixels::new(8, 16).unwrap())
            .unwrap();
        assert_eq!(
            backend.snapshot(SnapshotKind::SinceLast).unwrap().size,
            size(30, 6)
        );

        let mut out = Vec::new();
        let enter = InputEvent::Key(KeyEvent {
            key: Key::Enter,
            mods: Modifiers::NONE,
            consumed_mods: Modifiers::NONE,
            text: None,
            unshifted: None,
            action: KeyAction::Press,
            physical: None,
        });
        backend.encode_input(&enter, &mut out).unwrap();
        assert_eq!(out, b"\r");

        backend
            .feed(b"\x1b]2;un t\xc3\xadtulo\x07", &mut replies)
            .unwrap();
        assert_eq!(
            backend.drain_events(),
            [TermEvent::Title("un título".to_owned())]
        );
        assert!(backend.drain_events().is_empty());

        assert_eq!(backend.next_deadline(), None);
        let now = Instant::now();
        backend.tick(now);
        backend.feed(b"\x1b[?2026h", &mut replies).unwrap();
        let deadline = now + Duration::from_millis(150);
        assert_eq!(backend.next_deadline(), Some(deadline));
        backend.tick(deadline);
        assert_eq!(backend.next_deadline(), None);
        backend.set_color_scheme(ColorScheme::Dark).unwrap();

        backend
            .set_default_colors(&TerminalColors {
                foreground: Rgb::new(0xa1, 0xa2, 0xa3),
                background: Rgb::new(0xb1, 0xb2, 0xb3),
                cursor: Rgb::new(0xc1, 0xc2, 0xc3),
                palette: Palette::xterm([Rgb::default(); 16]),
            })
            .unwrap();
        replies.clear();
        backend
            .feed(b"\x1b]11;?\x07\x1b]4;17;?\x1b\\", &mut replies)
            .unwrap();
        assert_eq!(
            replies,
            b"\x1b]11;rgb:b1b1/b2b2/b3b3\x07\x1b]4;17;rgb:0000/0000/5f5f\x1b\\"
        );

        let bounds = backend.line_bounds();
        assert_eq!(bounds, LineBounds { first: 0, last: 5 });
        assert_eq!(backend.scrollback_text(LineRange::new(0, 1)), "hola");

        backend
            .feed(b"\r\n\n\n\n\nadi\xc3\xb3s\r\n\n", &mut replies)
            .unwrap();
        assert_eq!(backend.snapshot(SnapshotKind::Full).unwrap().top_line, 2);
        backend.scroll(Scroll::By(-9)).unwrap();
        let frame = backend.snapshot(SnapshotKind::SinceLast).unwrap();
        assert_eq!((frame.top_line, frame.lines_below()), (0, 2));
        assert_eq!(frame.rows[0].text().trim_end(), "hola");
        assert_eq!(frame.rows[5].text().trim_end(), "adiós");
    }

    /// Un `Vec` de backends distintos tras el mismo tipo.
    #[test]
    fn varios_backends_caben_en_la_misma_coleccion() {
        let mut backends: Vec<Box<dyn TerminalBackend>> = vec![
            Box::new(ToyBackend::new(size(10, 2))),
            Box::new(ToyBackend::new(size(40, 10))),
        ];
        let mut replies = Vec::new();
        for backend in &mut backends {
            backend.feed(b"x", &mut replies).unwrap();
        }
        let sizes: Vec<GridSize> = backends
            .iter_mut()
            .map(|backend| backend.snapshot(SnapshotKind::Full).unwrap().size)
            .collect();
        assert_eq!(sizes, [size(10, 2), size(40, 10)]);
    }

    /// No es `Send`: quien quiera uno que lo sea lo tiene que pedir, y el
    /// trait no lo promete. El objeto `dyn TerminalBackend` no implementa
    /// `Send`, así que no se puede mandar a otro hilo por descuido.
    #[test]
    fn el_objeto_no_es_send() {
        trait NotSend {
            const IS_SEND: bool;
        }
        impl<T: ?Sized> NotSend for T {
            const IS_SEND: bool = false;
        }
        struct Probe<T: ?Sized>(std::marker::PhantomData<T>);
        impl<T: ?Sized + Send> Probe<T> {
            const IS_SEND: bool = true;
        }
        // Si `dyn TerminalBackend` fuera `Send`, ganaría la constante propia
        // de `Probe`, que vale `true`.
        let is_send = [
            <Probe<dyn TerminalBackend>>::IS_SEND,
            <Probe<Vec<u8>>>::IS_SEND,
        ];
        assert_eq!(is_send, [false, true]);
    }

    #[test]
    fn los_tipos_del_trait_van_y_vuelven_por_json() {
        for (kind, json) in [
            (SnapshotKind::Full, r#""Full""#),
            (SnapshotKind::SinceLast, r#""SinceLast""#),
        ] {
            assert_eq!(serde_json::to_string(&kind).unwrap(), json);
            assert_eq!(serde_json::from_str::<SnapshotKind>(json).unwrap(), kind);
        }
        for (scheme, json) in [
            (ColorScheme::Light, r#""Light""#),
            (ColorScheme::Dark, r#""Dark""#),
        ] {
            assert_eq!(serde_json::to_string(&scheme).unwrap(), json);
            assert_eq!(serde_json::from_str::<ColorScheme>(json).unwrap(), scheme);
        }
    }

    #[test]
    fn el_aviso_de_tema_lleva_un_1_para_el_oscuro_y_un_2_para_el_claro() {
        assert_eq!(ColorScheme::Dark.report(), b"\x1b[?997;1n");
        assert_eq!(ColorScheme::Light.report(), b"\x1b[?997;2n");
    }
}
