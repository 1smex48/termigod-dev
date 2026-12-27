//! El trait [`TerminalHost`] y el anfitrión que vive en este mismo proceso.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};

use tg_pty::PtySystem;
use tg_types::{GridSize, TerminalId};
use tg_vt::{
    CellPixels, Frame, InputConfig, InputEvent, LineRange, Scroll, TerminalBackend,
    TerminalOptions, TextSpan,
};
use tokio::sync::oneshot;

use crate::actor::{self, Parts, Timing};
use crate::error::Failed;
use crate::inbox::{Command, ConsumerKey, Gone, Inbox, Reply};
use crate::recorder::Studio;
use crate::{OpenSpec, Result, TermUpdate, Theme};

/// Quien tiene los terminales.
///
/// En el hito 1 es [`InProcHost`], en este proceso. En el hito 4 los tendrá otro
/// proceso, y un cliente, en otro crate, cumplirá este mismo trait: por eso todo lo
/// que entra y sale se puede serializar, y nada de aquí supone que el terminal esté
/// cerca. También se puede cumplir con uno de mentira, para probar a quien lo usa.
///
/// Las órdenes sobre un terminal se cumplen en el orden en que se piden, y no
/// esperan a que se procese lo que el programa haya escrito antes. La excepción
/// son los cambios de tamaño ([`resize`](Self::resize)). Una orden a un terminal
/// que ya no está da un error que lo dice
/// ([`Error::is_closed`](crate::Error::is_closed)).
///
/// Dejar de esperar una respuesta no deshace lo pedido, salvo en
/// [`open`](Self::open).
///
/// Los métodos dan futuros `Send`, y se implementan con `async fn`. No se puede
/// usar como `dyn TerminalHost`: quien lo necesite se hace genérico.
pub trait TerminalHost: Send + Sync {
    /// De dónde salen las actualizaciones de un terminal.
    type Updates: Updates;

    /// Abre un terminal y lanza dentro su programa. Vuelve cuando el programa ya
    /// está en marcha, o con el motivo por el que no se pudo.
    ///
    /// Si se deja de esperar antes de que vuelva, el terminal se cierra: nadie
    /// sabría cuál es.
    fn open(&self, spec: OpenSpec) -> impl Future<Output = Result<TerminalId>> + Send;

    /// Empieza a mirar un terminal: da la pantalla entera y lo que vaya
    /// cambiando desde ahí.
    ///
    /// Puede haber varios mirando el mismo, y cada uno recibe lo suyo a su ritmo.
    /// Quien llega recibe en su primera actualización cómo está el terminal
    /// (título, carpeta, estado del programa y si acabó) y, si no había nadie
    /// mirando, los eventos que pasaron mientras. Quien solo escucha
    /// ([`listen`](Self::listen)) no cuenta como que mira.
    fn attach(&self, id: TerminalId)
    -> impl Future<Output = Result<(Frame, Self::Updates)>> + Send;

    /// Escucha un terminal sin mirarlo: da los eventos y cómo acaba, y **nunca un
    /// fotograma**. Es para enterarse de lo que cuenta un programa que no se ve.
    ///
    /// Por muchos que escuchen, si nadie mira la pantalla no se hace ninguno por lo que
    /// escriba el programa. Se hacen los de siempre, escuche alguien o no: como mucho uno
    /// cada vez que se cambia el tamaño ([`resize`](Self::resize)) o el tema
    /// ([`set_theme`](Self::set_theme)), y uno por segundo si se graba.
    ///
    /// Vale lo mismo que con [`attach`](Self::attach), con tres diferencias:
    ///
    /// - [`TermUpdate::frame`] es siempre `None`.
    /// - Al llegar se recibe cómo está el terminal (carpeta, estado del programa y si
    ///   acabó), y no lo que pasó antes: eso es de quien mire la pantalla.
    /// - El título no llega. Algunos programas lo cambian sin parar, y despertaría a
    ///   quien escucha para nada; quien lo enseña lo tiene en [`Frame::title`].
    fn listen(&self, id: TerminalId) -> impl Future<Output = Result<Self::Updates>> + Send;

    /// Le manda al programa una tecla, un clic, un pegado o el foco, según los
    /// modos que tenga puestos.
    ///
    /// Es un error si el programa no lee su entrada y ya no cabe más: entonces no
    /// se manda nada.
    ///
    /// Una tecla o un pegado que el programa recibe devuelve a la pantalla, si se
    /// había subido por el historial ([`scroll`](Self::scroll)): quien escribe
    /// quiere ver lo que escribe. Soltar la tecla, el ratón y el foco no.
    fn input(&self, id: TerminalId, event: InputEvent) -> impl Future<Output = Result<()>> + Send;

    /// Mueve por el historial la ventana que se ve, y el programa no se entera. La
    /// que se ve ahora la dicen [`Frame::top_line`], [`Frame::lines`] y
    /// [`Frame::lines_below`]. Vuelve cuando está hecho, y el fotograma llega como
    /// los demás.
    ///
    /// Es del terminal y no de quien mira, como el tamaño: todos los que miran el
    /// mismo ven lo mismo. Lo que escribe el programa no la mueve; lo que le pasa
    /// en los demás casos está en
    /// [`TerminalBackend::scroll`](tg_vt::TerminalBackend::scroll).
    fn scroll(&self, id: TerminalId, to: Scroll) -> impl Future<Output = Result<()>> + Send;

    /// Cambia el tamaño de la rejilla, y lo que mide una celda.
    ///
    /// Los seguidos se agrupan: el primero se hace en el acto, y del resto puede
    /// que solo se haga el último. Vuelve cuando se ha hecho ese cambio o uno
    /// posterior.
    fn resize(
        &self,
        id: TerminalId,
        size: GridSize,
        cell_px: CellPixels,
    ) -> impl Future<Output = Result<()>> + Send;

    /// Cambia el tema de todos los terminales abiertos. Los que se abran después
    /// llevan el suyo en [`OpenSpec::theme`].
    ///
    /// Los programas que hayan pedido enterarse reciben el aviso si es distinto
    /// del que había. Si algún terminal da un error, los demás cambian igual.
    fn set_theme(&self, theme: Theme) -> impl Future<Output = Result<()>> + Send;

    /// El texto de unas líneas, también las del historial, sin estilos y con un
    /// `\n` entre una y otra. Las que hay las dice [`Frame::lines`]; de las que se
    /// pidan de más no sale nada.
    ///
    /// El terminal no hace otra cosa mientras lo saca: el historial entero se
    /// pide por partes.
    fn scrollback_text(
        &self,
        id: TerminalId,
        range: LineRange,
    ) -> impl Future<Output = Result<String>> + Send;

    /// El texto que hay entre dos celdas, las dos incluidas, también en el
    /// historial: lo que se copia al seleccionarlo con el ratón. Lo explica
    /// [`TerminalBackend::text`].
    ///
    /// Es el que hay cuando se atiende, que puede no ser ya el que se veía al
    /// elegir las celdas. Como con
    /// [`scrollback_text`](Self::scrollback_text), el terminal no hace otra cosa
    /// mientras lo saca.
    fn text(&self, id: TerminalId, span: TextSpan) -> impl Future<Output = Result<String>> + Send;

    /// Cierra un terminal, con lo que diga su
    /// [`ClosePolicy`](tg_pty::ClosePolicy).
    ///
    /// **No espera a que acabe el programa.** Desde que vuelve, el terminal no
    /// admite órdenes, y los que lo miran siguen recibiendo lo que pase hasta la
    /// actualización que lleva [`ended`](TermUpdate::ended). Si a los 10 segundos
    /// queda algún programa, se mata.
    ///
    /// Cerrar uno que ya está cerrado no es un error.
    fn close(&self, id: TerminalId) -> impl Future<Output = Result<()>> + Send;
}

/// Lo que va pasando en un terminal, para uno de los que lo miran. Lo da
/// [`TerminalHost::attach`] o, para quien solo escucha, [`TerminalHost::listen`].
/// Soltarlo es dejar de mirar.
///
/// Se puede llevar a otra tarea.
pub trait Updates: Send + 'static {
    /// Espera a que haya algo nuevo, y lo da todo junto. `None` después de la
    /// última actualización, que es la que lleva [`TermUpdate::ended`].
    ///
    /// Los fotogramas van al ritmo de quien los pide: cada llamada da uno con todo
    /// lo que haya cambiado hasta ese momento, y lo que no se ha pedido no se
    /// acumula. Una vista llama cuando ya ha pintado el anterior.
    ///
    /// Se puede dejar de esperar sin perder nada: lo que llegue entre tanto sale en
    /// la llamada siguiente, seguido de lo más nuevo.
    fn next(&mut self) -> impl Future<Output = Option<TermUpdate>> + Send;
}

/// Los terminales, en este proceso: cada uno, en su hilo.
///
/// **Soltarlo cierra todos los terminales y espera a que acaben**, así que se
/// suelta desde un hilo que se pueda parar, nunca desde el de la interfaz ni
/// desde una tarea. Suele ser un instante y, como mucho, los 10 segundos de
/// plazo y otros 10 para que mueran los que haya que matar. Quien no quiera
/// esperar los cierra antes y mira cuándo acaban.
///
/// No necesita ningún runtime de tokio, ni al construirlo ni al usarlo.
pub struct InProcHost {
    parts: Arc<Parts>,
    pub(crate) timing: Timing,
    pub(crate) studio: Studio,
    terminals: Mutex<Terminals>,
}

#[derive(Default)]
struct Terminals {
    /// El número del último. No se repiten.
    last_id: u64,
    /// El del último enganche.
    last_consumer: ConsumerKey,
    open: HashMap<TerminalId, Terminal>,
}

struct Terminal {
    inbox: Arc<Inbox>,
    thread: JoinHandle<()>,
}

impl InProcHost {
    /// `ptys` abre los pseudoterminales, y `new_backend` crea el núcleo de cada
    /// uno, ya en su hilo.
    pub fn new(
        ptys: impl PtySystem + Send + Sync + 'static,
        new_backend: impl Fn(
            GridSize,
            TerminalOptions,
            InputConfig,
        ) -> tg_vt::Result<Box<dyn TerminalBackend>>
        + Send
        + Sync
        + 'static,
    ) -> Self {
        Self {
            parts: Arc::new(Parts {
                ptys: Box::new(ptys),
                new_backend: Box::new(new_backend),
            }),
            timing: Timing::default(),
            studio: Studio::default(),
            terminals: Mutex::default(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Terminals> {
        self.terminals
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn inbox(&self, id: TerminalId) -> Result<Arc<Inbox>, Failed> {
        let terminals = self.lock();
        match terminals.open.get(&id) {
            Some(terminal) => Ok(Arc::clone(&terminal.inbox)),
            None if (1..=terminals.last_id).contains(&id.get()) => Err(gone()),
            None => Err(Failed::closed("no existe ningún terminal con ese número")),
        }
    }

    /// Le manda una orden al terminal `id` y espera su respuesta. `doing` es lo
    /// que se dice si falla.
    async fn request<T>(
        &self,
        doing: &str,
        id: TerminalId,
        command: impl FnOnce(Reply<T>) -> Command,
    ) -> Result<T> {
        let answer = match self.inbox(id) {
            Ok(inbox) => ask(&inbox, command).await,
            Err(error) => Err(error),
        };
        answer.map_err(|error| error.during(format!("{doing} {id}")))
    }

    /// Engancha a alguien al terminal `id`, con lo que contesta el terminal.
    async fn join<T>(
        &self,
        doing: &str,
        id: TerminalId,
        command: impl FnOnce(ConsumerKey, Reply<T>) -> Command,
    ) -> Result<(T, InProcUpdates)> {
        let doing = || format!("{doing} {id}");
        let inbox = self.inbox(id).map_err(|error| error.during(doing()))?;
        let consumer = {
            let mut terminals = self.lock();
            terminals.last_consumer += 1;
            terminals.last_consumer
        };
        // Antes de pedirlo: si se deja de esperar, al soltarse se da de baja.
        let updates = InProcUpdates {
            inbox,
            consumer,
            asked: None,
            ended: false,
        };
        let answer = ask(&updates.inbox, |reply| command(consumer, reply))
            .await
            .map_err(|error| error.during(doing()))?;
        Ok((answer, updates))
    }
}

fn gone() -> Failed {
    Failed::closed("ya está cerrado")
}

/// Manda una orden y espera la respuesta.
async fn ask<T>(inbox: &Inbox, command: impl FnOnce(Reply<T>) -> Command) -> Result<T, Failed> {
    let (reply, answer) = oneshot::channel();
    inbox.send(command(reply)).map_err(|Gone| gone())?;
    answer.await.unwrap_or_else(|_| Err(gone()))
}

/// Manda cerrar un terminal, sin esperar a nada. Si ya no está, no hace falta.
fn close_now(inbox: &Inbox) {
    let _ = inbox.send(Command::Close(oneshot::channel().0));
}

/// Cierra el terminal si se suelta antes de tiempo.
struct CloseOnDrop<'a>(Option<&'a Inbox>);

impl Drop for CloseOnDrop<'_> {
    fn drop(&mut self) {
        if let Some(inbox) = self.0 {
            close_now(inbox);
        }
    }
}

impl TerminalHost for InProcHost {
    type Updates = InProcUpdates;

    async fn open(&self, spec: OpenSpec) -> Result<TerminalId> {
        let inbox = Arc::new(Inbox::default());
        let (opened, answer) = oneshot::channel();
        let id = {
            let mut terminals = self.lock();
            // Los que ya se han acabado.
            terminals
                .open
                .retain(|_, terminal| !terminal.thread.is_finished());
            terminals.last_id += 1;
            let id = TerminalId::new(terminals.last_id);
            let (inbox, parts, timing) = (Arc::clone(&inbox), Arc::clone(&self.parts), self.timing);
            let studio = self.studio.clone();
            // Todo se hace en el hilo del terminal: lanzar un programa puede
            // tardar, y el núcleo no se puede mover de hilo.
            let thread = thread::Builder::new()
                .name(id.to_string())
                .spawn({
                    let inbox = Arc::clone(&inbox);
                    move || actor::run(inbox, &parts, timing, &studio, spec, opened)
                })
                .map_err(|error| Failed::from(error).during(format!("abrir {id}")))?;
            terminals.open.insert(id, Terminal { inbox, thread });
            id
        };
        let mut unwanted = CloseOnDrop(Some(&inbox));
        let answer = answer
            .await
            .unwrap_or_else(|_| Err(Failed::closed("falló su hilo")));
        unwanted.0 = None;
        match answer {
            Ok(()) => Ok(id),
            Err(error) => Err(error.during(format!("abrir {id}"))),
        }
    }

    async fn attach(&self, id: TerminalId) -> Result<(Frame, InProcUpdates)> {
        self.join("mirar", id, Command::Attach).await
    }

    async fn listen(&self, id: TerminalId) -> Result<InProcUpdates> {
        let ((), updates) = self.join("escuchar", id, Command::Listen).await?;
        Ok(updates)
    }

    async fn input(&self, id: TerminalId, event: InputEvent) -> Result<()> {
        self.request("escribir en", id, |reply| Command::Input(event, reply))
            .await
    }

    async fn scroll(&self, id: TerminalId, to: Scroll) -> Result<()> {
        self.request("mover la pantalla de", id, |reply| {
            Command::Scroll(to, reply)
        })
        .await
    }

    async fn resize(&self, id: TerminalId, size: GridSize, cell_px: CellPixels) -> Result<()> {
        self.request("redimensionar", id, |reply| {
            Command::Resize(size, cell_px, reply)
        })
        .await
    }

    async fn set_theme(&self, theme: Theme) -> Result<()> {
        let theme = Arc::new(theme);
        // Se manda a todos antes de esperar a ninguno.
        let mut answers = Vec::new();
        for (&id, terminal) in &self.lock().open {
            let (reply, answer) = oneshot::channel();
            let command = Command::SetTheme(Arc::clone(&theme), reply);
            if terminal.inbox.send(command).is_ok() {
                answers.push((id, answer));
            }
        }
        let mut result = Ok(());
        for (id, answer) in answers {
            // El que se cierra mientras tanto ya no necesita tema.
            if let Ok(Err(error)) = answer.await {
                let error = error.during(format!("cambiar el tema de {id}"));
                if !error.is_closed() {
                    result = result.and(Err(error));
                }
            }
        }
        result
    }

    async fn scrollback_text(&self, id: TerminalId, range: LineRange) -> Result<String> {
        self.request("leer el texto de", id, |reply| Command::Lines(range, reply))
            .await
    }

    async fn text(&self, id: TerminalId, span: TextSpan) -> Result<String> {
        self.request("leer el texto de", id, |reply| Command::Text(span, reply))
            .await
    }

    async fn close(&self, id: TerminalId) -> Result<()> {
        // No existir sí es un error: no se ha cerrado nunca.
        let inbox = match self.inbox(id) {
            Ok(inbox) => inbox,
            Err(_) if (1..=self.lock().last_id).contains(&id.get()) => return Ok(()),
            Err(error) => return Err(error.during(format!("cerrar {id}"))),
        };
        match ask(&inbox, Command::Close).await {
            Err(error) if !error.is_closed() => Err(error.during(format!("cerrar {id}"))),
            _ => Ok(()),
        }
    }
}

impl Drop for InProcHost {
    fn drop(&mut self) {
        let terminals = self
            .terminals
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner);
        // Primero todos, para esperar a la vez y no a uno detrás de otro.
        for terminal in terminals.open.values() {
            close_now(&terminal.inbox);
        }
        for (_, terminal) in terminals.open.drain() {
            // Si acabó con un pánico, ya se ha contado.
            let _ = terminal.thread.join();
        }
    }
}

/// Las [`Updates`] de un terminal de este proceso. El fotograma se hace cuando se
/// pide.
pub struct InProcUpdates {
    inbox: Arc<Inbox>,
    consumer: ConsumerKey,
    /// Lo que se ha pedido y todavía no ha llegado.
    asked: Option<oneshot::Receiver<TermUpdate>>,
    ended: bool,
}

impl Updates for InProcUpdates {
    async fn next(&mut self) -> Option<TermUpdate> {
        if self.ended {
            return None;
        }
        if self.asked.is_none() {
            let (sender, receiver) = oneshot::channel();
            // Si el terminal se ha acabado se nota al esperar.
            let _ = self.inbox.send(Command::Next(self.consumer, sender));
            self.asked = Some(receiver);
        }
        let update = match &mut self.asked {
            Some(asked) => asked.await.ok(),
            None => None,
        };
        self.asked = None;
        let update = update
            .or_else(|| self.inbox.take_last(self.consumer))
            // Se acabó sin poder decir nada.
            .unwrap_or_else(|| TermUpdate {
                failure: Some("falló su hilo".to_owned()),
                ended: true,
                ..TermUpdate::default()
            });
        self.ended = update.ended;
        Some(update)
    }
}

impl Drop for InProcUpdates {
    fn drop(&mut self) {
        let _ = self.inbox.send(Command::Detach(self.consumer));
    }
}
