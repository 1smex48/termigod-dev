//! Lo que entra y lo que sale: las órdenes y los eventos.

use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;

use tg_settings::LoadedSettings;
use tg_term::{TermUpdate, Theme};
use tg_types::{GridSize, LayoutSpec, Surface, TerminalId};
use tg_vt::{CellPixels, Frame, InputEvent, Scroll, TextSpan};

use crate::Shell;

/// Lo que se le puede pedir al núcleo.
///
/// Las que hablan de un terminal se cumplen en el orden en que se mandan,
/// también las que llegan mientras se abre. Entre dos terminales, y entre un
/// terminal y lo demás, no hay orden.
///
/// Ninguna contesta por su cuenta: lo que haya que saber llega como un
/// [`Event`], y si algo no se pudo, como un [`Event::Error`].
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    /// Abre un terminal. Contesta [`Event::Opened`] o un error.
    Open(OpenTerminal),
    /// Le manda al programa una tecla, un clic, un pegado o el foco.
    Input {
        /// A cuál.
        terminal: TerminalId,
        /// Qué.
        event: InputEvent,
    },
    /// Mueve por el historial la ventana que se ve de un terminal, para todos los
    /// que lo miran. Dónde ha quedado, cuántas líneas hay y si está abajo lo dice
    /// el fotograma: [`Frame::top_line`], [`Frame::lines`] y
    /// [`Frame::lines_below`].
    ///
    /// Con una tecla o un pegado que reciba el programa
    /// ([`Input`](Self::Input)) vuelve abajo sola.
    Scroll {
        /// El de cuál.
        terminal: TerminalId,
        /// Adónde.
        to: Scroll,
    },
    /// Pide el texto que hay entre dos celdas de un terminal, también en el
    /// historial: lo que se copia al seleccionarlo con el ratón. Contesta
    /// [`Event::TextRead`] o un error.
    ///
    /// Es el que hay cuando se atiende: si el programa ha escrito mientras tanto,
    /// puede no ser ya el que se veía al elegir las celdas.
    ReadText {
        /// De cuál.
        terminal: TerminalId,
        /// De qué celda a qué celda, las dos incluidas y en cualquier orden.
        span: TextSpan,
    },
    /// Cambia el tamaño de la rejilla y lo que mide una celda. De varios
    /// seguidos puede que solo se haga el último.
    Resize {
        /// De cuál.
        terminal: TerminalId,
        /// Las columnas y las filas.
        size: GridSize,
        /// Lo que mide una celda.
        cell_px: CellPixels,
    },
    /// Cierra un terminal. No espera a su programa: que ya no queda nada dentro
    /// lo dice [`TermUpdate::ended`]. Cerrar uno que ya está cerrado no es un
    /// error.
    Close {
        /// Cuál.
        terminal: TerminalId,
    },
    /// Cambia el tema de los terminales abiertos y de los que se abran después.
    SetTheme(Box<Theme>),
    /// Guarda la disposición de una superficie, en lugar de la que hubiera.
    /// Contesta [`Event::LayoutSaved`] o un error.
    SaveLayout {
        /// Qué pone delante la ventana. Es también el nombre con el que se guarda.
        surface: Surface,
        /// La disposición.
        layout: LayoutSpec,
    },
    /// Lee la disposición guardada de una superficie. Contesta
    /// [`Event::LayoutLoaded`] o un error.
    LoadLayout {
        /// La de cuál.
        surface: Surface,
    },
    /// Apunta qué superficie se ve, para volver a ella al arrancar. Solo contesta si
    /// no se puede, con un error.
    SaveSurface {
        /// La que se ve.
        surface: Surface,
    },
    /// Pregunta qué superficie se veía la última vez. Contesta
    /// [`Event::SurfaceLoaded`] o un error.
    LoadSurface,
    /// Busca los shells instalados. Contesta [`Event::Shells`].
    DetectShells,
    /// Cierra la app: guarda las disposiciones que falten, cierra los terminales
    /// y para el núcleo. Lo último que llega es [`Event::Stopped`]. Lo que se
    /// mande después no hace nada.
    Quit,
}

/// Cómo se abre un terminal. Lo que no está aquí sale de los ajustes.
#[derive(Debug, Clone, PartialEq)]
pub struct OpenTerminal {
    /// Su número, que da
    /// [`CoreHandle::new_terminal_id`](crate::CoreHandle::new_terminal_id). Uno
    /// que ya se ha usado es un error, aunque ese terminal esté cerrado.
    pub terminal: TerminalId,
    /// El tamaño con el que nace.
    pub size: GridSize,
    /// Lo que mide una celda.
    pub cell_px: CellPixels,
    /// La carpeta, con la ruta completa. `None`: la del usuario.
    pub cwd: Option<PathBuf>,
    /// Uno de los de [`Event::Shells`]. `None`: el de los ajustes y, si no dicen
    /// ninguno, el primero que esté instalado.
    pub shell: Option<Shell>,
}

/// Lo que cuenta el núcleo.
///
/// Lo primero que recibe quien se suscribe es [`Settings`](Self::Settings), y
/// después un [`Opened`](Self::Opened) por cada terminal que ya esté abierto. Si
/// el núcleo ya se había parado, solo recibe [`Stopped`](Self::Stopped).
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// Los ajustes y los problemas del archivo: los de ahora al suscribirse, y
    /// los nuevos cada vez que cambia. De los que no se han leído solo queda el
    /// último, en el sitio del primero.
    ///
    /// El núcleo aplica los que le tocan (el shell, el historial, los formatos de
    /// teclado y la grabación) a los terminales que se abran desde entonces: en
    /// uno abierto no se pueden cambiar. Los demás son de la interfaz, y el tema
    /// también: sabe qué colores tiene y si el sistema está en claro o en oscuro, y
    /// manda [`Command::SetTheme`].
    Settings(Arc<LoadedSettings>),
    /// Hay un terminal, con su pantalla entera. Va antes que cualquier otra cosa
    /// de ese terminal, menos los errores que dicen por qué no llega: el de no
    /// poder abrirlo ([`Request::Open`]) o mirarlo ([`Request::Watch`]), y los que
    /// llevan [`gone`](Error::gone), porque el terminal ya no está.
    Opened {
        /// Cuál.
        terminal: TerminalId,
        /// Lo que se ve. Los cambios que lleguen se le aplican con
        /// [`Frame::apply`].
        screen: Frame,
    },
    /// Todo lo que ha pasado en un terminal desde la última vez: el fotograma, el
    /// título, la carpeta, los avisos y si acabó su programa.
    ///
    /// Hay como mucho uno por leer de cada terminal: el siguiente se hace cuando
    /// alguien se lleva este, con todo lo que haya cambiado hasta entonces. Quien
    /// pinta se los lleva una vez por fotograma, los de todos los terminales, y así
    /// ni se hacen de más ni se acumulan: ver [`Events`](crate::Events).
    Updated {
        /// De cuál.
        terminal: TerminalId,
        /// Qué ha pasado. Con [`TermUpdate::ended`] es el último.
        update: TermUpdate,
    },
    /// El texto que se pidió con [`Command::ReadText`].
    TextRead {
        /// De cuál.
        terminal: TerminalId,
        /// De dónde: lo mismo que se pidió.
        span: TextSpan,
        /// Vacío si de esas líneas ya no se conserva ninguna. Lo demás lo explica
        /// [`TerminalBackend::text`](tg_vt::TerminalBackend::text).
        text: String,
    },
    /// Se ha guardado una disposición, y ya está en el disco.
    LayoutSaved {
        /// La de esta superficie.
        surface: Surface,
    },
    /// Lo que había guardado.
    LayoutLoaded {
        /// De esta superficie.
        surface: Surface,
        /// `None` si no se ha guardado nunca: la de fábrica la da
        /// [`tg_types::preset`].
        layout: Option<LayoutSpec>,
    },
    /// La superficie que se veía la última vez.
    SurfaceLoaded {
        /// `None` si no se ha apuntado nunca.
        surface: Option<Surface>,
    },
    /// Los shells instalados, y el primero es el que se usa si los ajustes no
    /// dicen otro.
    Shells(Vec<Shell>),
    /// Algo que se pidió y no se pudo hacer.
    Error(Error),
    /// Se han tirado este número de eventos, los más antiguos, porque no se
    /// leían. Va justo delante de los que quedan. Nunca son de los que cuentan cómo
    /// está algo
    /// ([`Settings`](Self::Settings), [`Opened`](Self::Opened),
    /// [`Updated`](Self::Updated) y [`Stopped`](Self::Stopped)).
    Lost(u64),
    /// El núcleo se ha parado: es el último evento. Ya no queda ningún terminal,
    /// y lo que había que guardar está guardado, salvo que el disco no haya
    /// contestado en unos segundos.
    Stopped,
}

/// Qué se pedía cuando algo falló.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Request {
    /// Abrir ese terminal.
    Open(TerminalId),
    /// Escribir en él.
    Input(TerminalId),
    /// Moverlo por su historial.
    Scroll(TerminalId),
    /// Leer un trozo de su texto.
    ReadText(TerminalId),
    /// Cambiar su tamaño.
    Resize(TerminalId),
    /// Cerrarlo.
    Close(TerminalId),
    /// Ver lo que pasa en él. Le llega solo a quien no lo puede ver: para los
    /// demás no ha cambiado nada.
    Watch(TerminalId),
    /// Cambiar el tema.
    SetTheme,
    /// Guardar una disposición.
    SaveLayout(Surface),
    /// Leer una disposición.
    LoadLayout(Surface),
    /// Apuntar qué superficie se ve.
    SaveSurface,
    /// Preguntar qué superficie se veía.
    LoadSurface,
    /// Enterarse de los cambios del archivo de configuración.
    WatchSettings,
}

impl Request {
    /// De qué terminal se hablaba, si se hablaba de uno.
    pub fn terminal(self) -> Option<TerminalId> {
        match self {
            Self::Open(id)
            | Self::Input(id)
            | Self::Scroll(id)
            | Self::ReadText(id)
            | Self::Resize(id)
            | Self::Close(id)
            | Self::Watch(id) => Some(id),
            Self::SetTheme
            | Self::SaveLayout(_)
            | Self::LoadLayout(_)
            | Self::SaveSurface
            | Self::LoadSurface
            | Self::WatchSettings => None,
        }
    }
}

impl fmt::Display for Request {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Open(id) => write!(f, "abrir {id}"),
            Self::Input(id) => write!(f, "escribir en {id}"),
            Self::Scroll(id) => write!(f, "mover la pantalla de {id}"),
            Self::ReadText(id) => write!(f, "leer el texto de {id}"),
            Self::Resize(id) => write!(f, "redimensionar {id}"),
            Self::Close(id) => write!(f, "cerrar {id}"),
            Self::Watch(id) => write!(f, "mirar {id}"),
            Self::SetTheme => f.write_str("cambiar el tema"),
            Self::SaveLayout(surface) => write!(f, "guardar la disposición {}", name(*surface)),
            Self::LoadLayout(surface) => write!(f, "leer la disposición {}", name(*surface)),
            Self::SaveSurface => f.write_str("recordar la disposición que se ve"),
            Self::LoadSurface => f.write_str("leer qué disposición se veía"),
            Self::WatchSettings => f.write_str("vigilar los ajustes"),
        }
    }
}

/// Cómo se llama una superficie en un mensaje.
fn name(surface: Surface) -> &'static str {
    match surface {
        Surface::TerminalFirst => "«terminal delante»",
        Surface::EditorFirst => "«editor delante»",
        Surface::AgentsFirst => "«agentes delante»",
    }
}

/// Algo que se pidió y no se pudo hacer.
///
/// Les llega a todos los suscriptores, lo pidiera quien lo pidiera. Pero uno de un
/// terminal que sigue abierto no le llega a quien todavía no tiene su
/// [`Event::Opened`].
///
/// ```
/// use tg_core::{Error, Request};
/// use tg_types::TerminalId;
///
/// let error = Error {
///     request: Request::Input(TerminalId::new(3)),
///     detail: "ya está cerrado".to_owned(),
///     gone: true,
/// };
/// assert_eq!(error.to_string(), "no se pudo escribir en term-3: ya está cerrado");
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    /// Qué se pedía, y para qué terminal.
    pub request: Request,
    /// Qué pasó, para enseñárselo a una persona.
    pub detail: String,
    /// Si es que el terminal no está, porque no se pudo abrir o porque se ha
    /// cerrado. Con [`Request::Open`] hay que decirlo; con los demás es lo normal
    /// cuando se cruzan una orden y un cierre.
    pub gone: bool,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "no se pudo {}: {}", self.request, self.detail)
    }
}

impl std::error::Error for Error {}
