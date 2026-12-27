//! Lo que entra y lo que sale: las órdenes y los eventos.

use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;

use tg_sessions::{Created, FolderInfo, FoundAgent, NewSession, Removal, Resume, Sessions};
use tg_settings::LoadedSettings;
use tg_term::{TermUpdate, Theme};
use tg_types::{GridSize, LayoutSpec, SessionId, Surface, TerminalId};
use tg_vt::{CellPixels, Frame, InputEvent, Scroll, TextSpan};
use tg_worktree::{Losses, RemoveMode, WorktreeId};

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
    ///
    /// Con el de una sesión de agente sí lo es, y no se cierra: mataría al agente sin
    /// pedirle antes que salga. Para eso está [`SessionCommand::Stop`].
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
    /// Apunta la pantalla principal que ha elegido el usuario. Solo contesta si no se
    /// puede, con un error.
    ///
    /// No es [`SaveSurface`](Self::SaveSurface), que apunta la que se ve sin que nadie
    /// haya elegido nada.
    SaveMainSurface {
        /// La que ha elegido.
        surface: Surface,
    },
    /// Pregunta qué pantalla principal eligió el usuario. Contesta
    /// [`Event::MainSurfaceLoaded`] o un error.
    LoadMainSurface,
    /// Algo de las sesiones de agentes.
    Session(SessionCommand),
    /// Busca los shells instalados. Contesta [`Event::Shells`].
    DetectShells,
    /// Cierra la app: guarda las disposiciones que falten, cierra los terminales
    /// y para el núcleo. Lo último que llega es [`Event::Stopped`]. Lo que se
    /// mande después no hace nada.
    Quit,
}

/// Lo que se le puede pedir de las sesiones de agentes.
///
/// Con la primera, la que sea, el núcleo empieza a llevarlas; hasta entonces no lee ni
/// escribe nada suyo. Desde ahí, cómo están todas llega en [`Event::Sessions`], y casi todo
/// lo que se pide se ve en la foto siguiente. Lo que no se puede llega como un
/// [`Event::Error`], menos si es que el usuario ha parado la sesión mientras se creaba o se
/// lanzaba: eso no es un error, y lo dice la foto.
///
/// **Si se cae quien las lleva**, llega un error de [`Request::LoadSessions`]. Vale por la
/// respuesta de lo que se estuviera haciendo, no hay más fotos, y desde entonces todo lo que se
/// pida contesta con un error.
///
/// **Aquí no va nunca un programa que ejecutar**: solo qué agente, en qué carpeta y con qué
/// nombre. El programa lo busca el núcleo, y lo demás sale de los ajustes del usuario.
///
/// ```no_run
/// use tg_core::session::{AgentId, NewSession};
/// use tg_core::{Command, CoreHandle, SessionCommand};
/// # fn example(core: &CoreHandle, agent: AgentId) {
/// core.send(Command::Session(SessionCommand::Create(NewSession {
///     id: core.new_session_id(),
///     agent,
///     name: "Arreglar el menú".to_owned(),
///     folder: "/home/ana/proyecto".into(),
///     worktree: true,
///     from: None,
/// })));
/// # }
/// ```
#[derive(Debug, Clone, PartialEq)]
pub enum SessionCommand {
    /// Nada más que empezar a llevarlas. Lo manda quien las quiere ver.
    Load,
    /// Reanuda las que estaban en marcha cuando se cerró la app, si es lo que dicen los
    /// ajustes. **Solo cuenta la primera vez.**
    ///
    /// La manda la interfaz, y no la hace sola el núcleo, porque es ella quien sabe cuándo
    /// hay una ventana y lo que mide: antes va [`SetSize`](Self::SetSize).
    Restore,
    /// Con qué tamaño nacen, desde ahora, los terminales de las sesiones. Es uno para
    /// todas: el de cada una se corrige con [`Command::Resize`] en cuanto se enseña.
    SetSize {
        /// Las columnas y las filas.
        size: GridSize,
        /// Lo que mide una celda.
        cell_px: CellPixels,
    },
    /// Qué sesiones se están enseñando, **todas**: sustituyen a las de antes. Puede nombrar
    /// una que todavía no existe.
    ///
    /// Del terminal de cada una, el que tenga ahora y los que vaya teniendo, llegan
    /// [`Event::Opened`] y [`Event::Updated`]. De los demás no llega nada, y no hacen
    /// fotogramas para nadie. Al volver a enseñar una llega otro `Opened`, con la pantalla
    /// de ese momento.
    Show {
        /// Las que tienen un panel a la vista.
        sessions: Vec<SessionId>,
        /// Si la ventana está delante. Entonces el usuario las está viendo, y si una acaba
        /// no queda «lista para revisar».
        in_front: bool,
    },
    /// Crea una y lanza su agente. Contesta [`Event::SessionCreated`] o un error, y con un
    /// error no queda sesión. Está en la foto desde el primer momento.
    Create(NewSession),
    /// Vuelve a lanzar el agente de una parada. Si no se puede, queda dicho también en su
    /// fase.
    Resume {
        /// Cuál.
        session: SessionId,
        /// Con la conversación que tenía, o con otra.
        what: Resume,
    },
    /// Le pide al agente que salga y, si no, lo mata con todo lo que haya lanzado. Si se
    /// está creando o lanzando, lo corta.
    Stop {
        /// Cuál.
        session: SessionId,
    },
    /// La para, si hace falta, y la aparta. Su carpeta se queda.
    Archive {
        /// Cuál.
        session: SessionId,
    },
    /// Da una por vista sin enseñarla.
    MarkSeen {
        /// Cuál.
        session: SessionId,
    },
    /// La quita, y si se pide, con su carpeta. Tiene que estar parada.
    ///
    /// Si se perdería algo no se toca nada y llega [`Event::WouldLose`]. Se confirma
    /// pidiéndolo otra vez con la misma lista, en [`RemoveMode::Discard`].
    Remove {
        /// Cuál.
        session: SessionId,
        /// Qué se quita con ella.
        removal: Removal,
    },
    /// Quita una carpeta de trabajo que no es de ninguna sesión, una de
    /// [`Sessions::leftovers`]. Se confirma igual.
    RemoveLeftover {
        /// Cuál.
        folder: WorktreeId,
        /// Si se puede perder algo.
        mode: RemoveMode,
    },
    /// Busca los agentes instalados. Contesta [`Event::Agents`], y puede tardar medio
    /// minuto: a cada uno se le pregunta su versión. Si ya se están buscando, no se vuelve
    /// a empezar.
    FindAgents,
    /// Mira qué hay en una carpeta, para crear ahí una sesión. Contesta
    /// [`Event::FolderLooked`].
    LookAt {
        /// La carpeta, con la ruta completa.
        folder: PathBuf,
    },
    /// Vuelve a mirar git en la carpeta de una. Si algo trabaja en ella, los cambios sin
    /// guardar se quedan para cuando acabe: mirarlos abre los archivos.
    Refresh {
        /// En la de cuál.
        session: SessionId,
    },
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
    /// ninguno, el primero que esté instalado. **No se comprueba que sea de esos**: se
    /// ejecuta el que se dé.
    pub shell: Option<Shell>,
}

/// Lo que cuenta el núcleo.
///
/// Lo primero que recibe quien se suscribe es [`Settings`](Self::Settings), y
/// después un [`Opened`](Self::Opened) por cada terminal que ya esté abierto. Si el núcleo
/// lleva ya las sesiones de agentes, también [`Sessions`](Self::Sessions), y de los
/// terminales de las sesiones, solo los de las que se están enseñando
/// ([`SessionCommand::Show`]). Si el núcleo ya se había parado, solo recibe
/// [`Stopped`](Self::Stopped).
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
    ///
    /// El de una sesión de agente es uno más. De qué sesión es lo dice la foto
    /// ([`SessionInfo::terminal`](crate::session::SessionInfo::terminal)), que va siempre
    /// delante.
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
    /// La pantalla principal que eligió el usuario.
    MainSurfaceLoaded {
        /// `None` si todavía no ha elegido ninguna.
        surface: Option<Surface>,
    },
    /// Los shells instalados, y el primero es el que se usa si los ajustes no
    /// dicen otro.
    Shells(Vec<Shell>),
    /// Cómo están todas las sesiones de agentes: ahora, al empezar a llevarlas o al
    /// suscribirse, y cada vez que cambia algo que se vea. Es la lista entera, y de las que
    /// no se han leído solo queda la última, en el sitio de la primera.
    ///
    /// Va delante de lo que dependa de ella: cuando llega una respuesta, o el
    /// [`Opened`](Self::Opened) del terminal de una sesión, la foto que lo dice ya ha
    /// llegado. Después de [`Command::Quit`] no llega ninguna.
    ///
    /// No lleva nada de lo que escribe un agente: ni su título, ni sus mensajes.
    Sessions(Arc<Sessions>),
    /// Una sesión está creada, con lo que hay que contarle al usuario. Que su agente haya
    /// arrancado lo dice su fase.
    SessionCreated {
        /// Cuál.
        session: SessionId,
        /// Los avisos de su carpeta, y cómo fue la orden de preparación.
        created: Created,
    },
    /// No se ha quitado una carpeta porque se perdería esto, que solo está ahí. Para
    /// quitarla igual se devuelve la misma lista: ver [`SessionCommand::Remove`].
    WouldLose {
        /// Lo que se quería quitar.
        what: Removing,
        /// Lo que se perdería, entero.
        losses: Losses,
    },
    /// Los agentes que Termigod conoce, y cuáles se pueden usar.
    Agents(Vec<FoundAgent>),
    /// Lo que hay en una carpeta.
    FolderLooked {
        /// La que se pidió, tal cual: dos pueden contestar en otro orden.
        folder: PathBuf,
        /// O por qué no se puede trabajar en ella, para enseñárselo a una persona. Que git
        /// no conteste no es un error: lo dice
        /// [`FolderInfo::problem`](crate::session::FolderInfo::problem).
        found: Result<FolderInfo, String>,
    },
    /// Algo que se pidió y no se pudo hacer.
    Error(Error),
    /// Se han tirado este número de eventos, los más antiguos, porque no se
    /// leían. Va justo delante de los que quedan. Nunca son de los que cuentan cómo
    /// está algo
    /// ([`Settings`](Self::Settings), [`Sessions`](Self::Sessions),
    /// [`Opened`](Self::Opened), [`Updated`](Self::Updated) y
    /// [`Stopped`](Self::Stopped)).
    Lost(u64),
    /// El núcleo se ha parado: es el último evento. Ya no queda ningún terminal,
    /// y lo que había que guardar está guardado, salvo que el disco no haya
    /// contestado en unos segundos.
    Stopped,
}

/// Qué carpeta se quería quitar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Removing {
    /// La de esta sesión, con ella.
    Session(SessionId),
    /// Esta, que no es de ninguna.
    Leftover(WorktreeId),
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
    /// Apuntar la pantalla principal.
    SaveMainSurface,
    /// Preguntar cuál es.
    LoadMainSurface,
    /// Llevar las sesiones de agentes, o buscar los agentes si ya no hay quien lo haga: ver
    /// [`SessionCommand`].
    LoadSessions,
    /// Crear esa sesión.
    CreateSession(SessionId),
    /// Volver a lanzar su agente.
    ResumeSession(SessionId),
    /// Pararla.
    StopSession(SessionId),
    /// Apartarla.
    ArchiveSession(SessionId),
    /// Quitarla.
    RemoveSession(SessionId),
    /// Quitar una carpeta que no es de ninguna sesión.
    RemoveLeftover,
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
            | Self::SaveMainSurface
            | Self::LoadMainSurface
            | Self::LoadSessions
            | Self::CreateSession(_)
            | Self::ResumeSession(_)
            | Self::StopSession(_)
            | Self::ArchiveSession(_)
            | Self::RemoveSession(_)
            | Self::RemoveLeftover
            | Self::WatchSettings => None,
        }
    }

    /// De qué sesión se hablaba, si se hablaba de una.
    pub fn session(self) -> Option<SessionId> {
        match self {
            Self::CreateSession(id)
            | Self::ResumeSession(id)
            | Self::StopSession(id)
            | Self::ArchiveSession(id)
            | Self::RemoveSession(id) => Some(id),
            _ => None,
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
            Self::SaveMainSurface => f.write_str("guardar la pantalla principal"),
            Self::LoadMainSurface => f.write_str("leer cuál es la pantalla principal"),
            Self::LoadSessions => f.write_str("llevar las sesiones"),
            // Su número no le dice nada a nadie: son los milisegundos de cuando se creó.
            Self::CreateSession(_) => f.write_str("crear la sesión"),
            Self::ResumeSession(_) => f.write_str("reanudar la sesión"),
            Self::StopSession(_) => f.write_str("parar la sesión"),
            Self::ArchiveSession(_) => f.write_str("archivar la sesión"),
            Self::RemoveSession(_) => f.write_str("quitar la sesión"),
            Self::RemoveLeftover => f.write_str("quitar la carpeta"),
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
    /// cerrado, o que la sesión ya no existe. Con [`Request::Open`] hay que decirlo; con
    /// los demás es lo normal cuando se cruzan una orden y un cierre.
    pub gone: bool,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "no se pudo {}: {}", self.request, self.detail)
    }
}

impl std::error::Error for Error {}
