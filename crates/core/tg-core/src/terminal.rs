//! Un terminal visto desde el núcleo: la tarea que lo abre y cumple sus órdenes,
//! y la que lleva lo que pasa en él a cada suscriptor.
//!
//! El de una sesión de agente lo abre el gestor de las sesiones (`agents/terminals.rs`), y
//! desde ahí es uno más.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::pin::pin;
use std::sync::Arc;
use std::time::Duration;

use tg_pty::{ClosePolicy, CommandSpec, GlyphWidth, SpawnSpec};
use tg_settings::{InputSettings, LoadedSettings, Settings};
use tg_term::{HiddenQueries, OpenSpec, TerminalHost, Theme, Updates};
use tg_types::{GridSize, TerminalId};
use tg_vt::{CellPixels, InputConfig, InputEvent, Scroll, TerminalOptions, TextSpan};
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::sync::{Semaphore, watch};
use tokio::task::AbortHandle;
use tokio::time::timeout;

use crate::env::Env;
use crate::mailbox::{Sink, Subscribers};
use crate::shells::Launch;
use crate::terminals::{Numbers, Terminals};
use crate::{Error, Event, OpenTerminal, Request, packaged};

/// El tamaño de un terminal: las columnas y las filas, y lo que mide una celda.
pub(crate) type Cells = (GridSize, CellPixels);

/// Lo que usan todas las tareas.
///
/// **El orden de los campos es el de cerrar**: primero el anfitrión, que cierra
/// los terminales y espera, y al final los suscriptores, que reciben entonces su
/// último evento.
pub(crate) struct Shared<H> {
    /// Los terminales, o por qué no puede haberlos.
    pub(crate) host: Result<H, String>,
    pub(crate) env: Arc<Env>,
    /// Los de ahora: valen para los que se abran.
    pub(crate) settings: watch::Sender<Arc<LoadedSettings>>,
    pub(crate) theme: watch::Sender<Theme>,
    /// Con qué tamaño nace el terminal de un agente.
    pub(crate) agent_cells: watch::Sender<Cells>,
    /// Dónde se graba si los ajustes no dicen otro sitio.
    pub(crate) recordings_dir: PathBuf,
    /// Se abre de uno en uno. En macOS, dos programas que nacen en el mismo
    /// instante pueden dejar parado a quien los lanza (nota 0003, «paquete P15»),
    /// y en Windows, con muchos a la vez alguno nace sordo (nota 0009, punto 11).
    pub(crate) turn: Semaphore,
    /// Lo que se espera a un terminal antes de atender a los demás.
    pub(crate) patience: Duration,
    pub(crate) numbers: Arc<Numbers>,
    pub(crate) terminals: Terminals,
    pub(crate) subscribers: Subscribers,
}

/// Lo que se le pide a un terminal.
pub(crate) enum Order {
    /// Alguien más mira.
    Watch(Arc<Sink>),
    /// Ya no mira nadie: ha dejado de enseñarse.
    Unwatch,
    Input(InputEvent),
    Scroll(Scroll),
    ReadText(TextSpan),
    Resize(GridSize, CellPixels),
    Close,
}

impl Order {
    /// Cómo se llama lo que pide, si no poder hacerlo es un error. Cerrar uno que
    /// ya no está no lo es, ni que ya no haya nada que mirar.
    pub(crate) fn request(&self, id: TerminalId) -> Option<Request> {
        match self {
            Self::Watch(_) | Self::Unwatch | Self::Close => None,
            Self::Input(_) => Some(Request::Input(id)),
            Self::Scroll(_) => Some(Request::Scroll(id)),
            Self::ReadText(_) => Some(Request::ReadText(id)),
            Self::Resize(..) => Some(Request::Resize(id)),
        }
    }
}

/// Abre un terminal con un shell y cumple sus órdenes hasta que se cierra.
pub(crate) async fn run<H: TerminalHost>(
    shared: Arc<Shared<H>>,
    open: OpenTerminal,
    settings: Arc<LoadedSettings>,
    orders: UnboundedReceiver<Order>,
) {
    let id = open.terminal;
    let inside = open_shell(&shared, open, &settings.settings).await;
    if let Err(detail) = &inside {
        let subscribers = &shared.subscribers;
        subscribers.error(Request::Open(id), detail.as_str(), true);
    }
    attend(&shared, id, inside.ok(), orders).await;
}

/// Cumple las órdenes de un terminal hasta que se cierra. `inside` es su número en el
/// anfitrión, si se ha llegado a abrir.
pub(crate) async fn attend<H: TerminalHost>(
    shared: &Shared<H>,
    id: TerminalId,
    inside: Option<TerminalId>,
    mut orders: UnboundedReceiver<Order>,
) {
    if let (Ok(host), Some(inside)) = (&shared.host, inside) {
        serve(shared, host, id, inside, &mut orders).await;
    }
    // Lo que ya se había pedido y lo que se pida desde aquí no tiene a quién.
    orders.close();
    while let Some(order) = orders.recv().await {
        if let Some(request) = order.request(id) {
            shared.subscribers.error(request, CLOSED, true);
        }
    }
}

/// Lo que se dice de un terminal que ya no está.
pub(crate) const CLOSED: &str = "ya está cerrado";

/// Abre un terminal con el shell que toque, y da el número que tiene en el anfitrión.
async fn open_shell<H: TerminalHost>(
    shared: &Shared<H>,
    open: OpenTerminal,
    settings: &Settings,
) -> Result<TerminalId, String> {
    // Si no puede haber terminales, no hace falta buscar nada.
    shared.host.as_ref().map_err(Clone::clone)?;
    let (env, shell) = (Arc::clone(&shared.env), settings.shell.clone());
    let launch = tokio::task::spawn_blocking(move || {
        Launch::find(&env, open.shell, shell.as_ref(), open.cwd)
    });
    let launch = launch.await.map_err(|error| error.to_string())??;
    let program = Program::shell(launch, &shared.env, settings, &shared.recordings_dir);
    let opened = open_in(shared, program, settings, (open.size, open.cell_px)).await;
    opened.map_err(|error| error.detail().to_owned())
}

/// Abre un terminal en el anfitrión, cuando le toque, y da el número que tiene allí.
pub(crate) async fn open_in<H: TerminalHost>(
    shared: &Shared<H>,
    program: Program,
    settings: &Settings,
    cells: Cells,
) -> tg_term::Result<TerminalId> {
    let host = shared.host()?;
    let turn = shared.turn.acquire().await;
    let theme = shared.theme.borrow().clone();
    let spec = open_spec(program, settings, cells, theme.clone());
    let mut opening = pin!(host.open(spec));
    let opened = match timeout(shared.patience, &mut opening).await {
        Ok(opened) => opened,
        Err(_) => {
            drop(turn);
            opening.await
        }
    };
    let inside = opened?;
    // Un cambio de tema solo llega a los que ya están abiertos: si ha habido uno
    // mientras tanto, se repite.
    if *shared.theme.borrow() != theme {
        shared.theme.send_modify(|_| ());
    }
    Ok(inside)
}

impl<H> Shared<H> {
    /// El anfitrión, o el error de que no puede haber terminales.
    pub(crate) fn host(&self) -> tg_term::Result<&H> {
        let host = self.host.as_ref();
        host.map_err(|why| tg_term::Error::closed("abrir un terminal", why))
    }
}

#[cfg(test)]
impl<H> Shared<H> {
    /// Uno para un test que no arranca el núcleo, con ese anfitrión y nada más.
    pub(crate) fn with_host(host: Result<H, String>) -> Self {
        use tg_vt::{ColorScheme, Palette, Rgb, TerminalColors};
        let black = Rgb::new(0, 0, 0);
        let theme = Theme {
            scheme: ColorScheme::Dark,
            colors: TerminalColors {
                foreground: black,
                background: black,
                cursor: black,
                palette: Palette::xterm([black; 16]),
            },
        };
        Self {
            host,
            env: Arc::new(Env::new(Vec::new())),
            settings: watch::Sender::default(),
            theme: watch::Sender::new(theme),
            agent_cells: watch::Sender::new(crate::agents::CELLS),
            recordings_dir: PathBuf::new(),
            turn: Semaphore::new(1),
            patience: Duration::ZERO,
            numbers: Arc::default(),
            terminals: Terminals::default(),
            subscribers: Subscribers::default(),
        }
    }
}

/// Lo que cambia entre un shell y un agente: qué se lanza y cómo se trata.
pub(crate) struct Program {
    pub(crate) program: PathBuf,
    pub(crate) args: Vec<OsString>,
    pub(crate) cwd: PathBuf,
    /// El entero, con lo que dice de nuestro terminal.
    pub(crate) env: Vec<(OsString, OsString)>,
    pub(crate) on_close: ClosePolicy,
    /// En qué carpeta se graba, si se graba.
    pub(crate) record_to: Option<PathBuf>,
}

impl Program {
    fn shell(launch: Launch, env: &Env, settings: &Settings, recordings_dir: &Path) -> Self {
        let recording = &settings.recording;
        let chosen = recording.directory.as_ref();
        let folder = chosen.map_or(recordings_dir, |directory| directory.as_path());
        Self {
            program: launch.program,
            args: launch.args.into_iter().map(Into::into).collect(),
            cwd: launch.cwd,
            env: env.for_program(),
            // Es un terminal de usuario: lo que se haya lanzado suelto sigue vivo.
            on_close: ClosePolicy::LeaveDetached,
            record_to: recording.enabled.then(|| folder.to_owned()),
        }
    }
}

/// Todo lo que se le da al anfitrión para abrir un terminal: el único sitio en
/// el que se decide. Lo que haya que pasar de los ajustes a un terminal nuevo va
/// aquí, y si no es igual para un shell que para un agente, en [`Program`].
fn open_spec(
    program: Program,
    settings: &Settings,
    (size, cell_px): Cells,
    theme: Theme,
) -> OpenSpec {
    OpenSpec {
        spawn: SpawnSpec {
            command: CommandSpec::Args {
                program: program.program,
                args: program.args,
            },
            cwd: program.cwd,
            env: program.env,
            size,
            // Tienen que medir igual los glifos: va con `grapheme_clustering`.
            glyph_width: GlyphWidth::Grapheme,
            on_close: program.on_close,
        },
        cell_px,
        options: TerminalOptions {
            scrollback_lines: settings.terminal.scrollback_lines.get(),
            scrollback_max_bytes: None,
            grapheme_clustering: true,
            resize_pulls_scrollback: packaged::RESIZE_PULLS_SCROLLBACK,
            // Apagadas hasta que la vista las pinte (nota 0004).
            kitty_image_storage_limit: 0,
        },
        input: input_config(settings.input),
        theme,
        record_to: program.record_to,
        hidden_queries: HiddenQueries::default(),
    }
}

/// Los ajustes del teclado, como los quiere el núcleo de terminal. Son el mismo
/// par de interruptores: `tg-settings` no depende de `tg-vt` (nota 0008, punto 2).
fn input_config(settings: InputSettings) -> InputConfig {
    InputConfig {
        kitty_keyboard: settings.kitty_keyboard,
        win32_input: settings.win32_input,
    }
}

/// Cumple las órdenes de una en una. Acaba cuando el terminal deja de atender.
async fn serve<H: TerminalHost>(
    shared: &Shared<H>,
    host: &H,
    id: TerminalId,
    inside: TerminalId,
    orders: &mut UnboundedReceiver<Order>,
) {
    // Los que ya tienen su pantalla, y las tareas que les llevan lo que va pasando.
    let mut watching = Subscribers::default();
    let mut carrying: Vec<AbortHandle> = Vec::new();
    let mut next = None;
    loop {
        let order = match next.take() {
            Some(order) => order,
            None => match orders.recv().await {
                Some(order) => order,
                None => return,
            },
        };
        let (request, done) = match order {
            Order::Watch(sink) => match host.attach(inside).await {
                Ok((screen, updates)) => {
                    // Se deja aquí, y no en la otra tarea, para que vaya delante
                    // de los errores de las órdenes que siguen.
                    let taken = sink.send_state(Event::Opened {
                        terminal: id,
                        screen,
                    });
                    watching.add(Arc::clone(&sink));
                    let task = tokio::spawn(carry(sink, id, taken, updates));
                    carrying.retain(|task| !task.is_finished());
                    carrying.push(task.abort_handle());
                    continue;
                }
                Err(error) => {
                    // Se le dice solo a él: a los demás no les falta nada.
                    let gone = error.is_closed();
                    sink.send(Event::Error(Error {
                        request: Request::Watch(id),
                        detail: error.detail().to_owned(),
                        gone,
                    }));
                    if gone {
                        return;
                    }
                    continue;
                }
            },
            Order::Unwatch => {
                // El runtime es de un solo hilo: ninguna está a medias, y no dejan nada más.
                carrying.drain(..).for_each(|task| task.abort());
                for sink in std::mem::take(&mut watching).list() {
                    sink.forget(id);
                }
                continue;
            }
            Order::Input(event) => (Request::Input(id), host.input(inside, event).await),
            Order::Scroll(to) => (Request::Scroll(id), host.scroll(inside, to).await),
            Order::ReadText(span) => {
                let read = host.text(inside, span).await;
                let done = read.map(|text| {
                    watching.send(Event::TextRead {
                        terminal: id,
                        span,
                        text,
                    });
                });
                (Request::ReadText(id), done)
            }
            Order::Resize(mut size, mut cell_px) => {
                // Al arrastrar un borde llegan más deprisa de lo que se hacen: de
                // los que esperan seguidos, solo el último.
                while let Ok(order) = orders.try_recv() {
                    let Order::Resize(newer, newer_px) = order else {
                        next = Some(order);
                        break;
                    };
                    (size, cell_px) = (newer, newer_px);
                }
                let done = host.resize(inside, size, cell_px).await;
                (Request::Resize(id), done)
            }
            Order::Close => {
                if let Err(error) = host.close(inside).await {
                    let request = Request::Close(id);
                    shared.subscribers.error(request, error.detail(), true);
                }
                return;
            }
        };
        if let Err(error) = done {
            if error.is_closed() {
                shared.subscribers.error(request, error.detail(), true);
                return;
            }
            // El terminal sigue: a quien no lo tiene todavía no se le habla de él.
            watching.error(request, error.detail(), false);
        }
    }
}

/// Lleva a un suscriptor lo que va pasando en un terminal. No pide lo siguiente
/// hasta que se han llevado lo anterior: ese es el freno, y así lo que no se lee
/// lo junta `tg-term` en vez de acumularse aquí.
async fn carry<U: Updates>(
    sink: Arc<Sink>,
    terminal: TerminalId,
    mut taken: tokio::sync::oneshot::Receiver<()>,
    mut updates: U,
) {
    loop {
        // Acaba al soltarse el evento, y con un valor si nadie lo ha visto ni lo va a ver.
        let is_withdrawn = taken.await.is_ok();
        if is_withdrawn || sink.is_abandoned() {
            return;
        }
        let Some(update) = updates.next().await else {
            return;
        };
        taken = sink.send_state(Event::Updated { terminal, update });
    }
}

#[cfg(test)]
mod tests {
    use tg_settings::{AbsolutePath, ScrollbackLines};
    use tg_vt::{ColorScheme, Palette, Rgb, TerminalColors};

    use super::*;

    /// Entero, y con valores que no son los de serie en todo lo que sale de fuera.
    #[test]
    fn lo_que_se_le_da_a_un_terminal_al_abrirlo() {
        let env = Env::new(vec![("CLAVE".into(), "valor".into())]);
        let mut settings = Settings::default();
        settings.terminal.scrollback_lines = ScrollbackLines::new(123).unwrap();
        settings.input.win32_input = false;
        settings.recording.enabled = true;
        let launch = || Launch {
            program: "programa".into(),
            args: vec!["a b".to_owned()],
            cwd: "carpeta".into(),
        };
        let size = GridSize::new(81, 25).unwrap();
        let cell_px = CellPixels::new(9, 17).unwrap();
        let color = |red| Rgb::new(red, 2, 3);
        let theme = Theme {
            scheme: ColorScheme::Light,
            colors: TerminalColors {
                foreground: color(1),
                background: color(2),
                cursor: color(3),
                palette: Palette::xterm([color(4); 16]),
            },
        };
        let expected = OpenSpec {
            spawn: SpawnSpec {
                command: CommandSpec::Args {
                    program: "programa".into(),
                    args: vec!["a b".into()],
                },
                cwd: "carpeta".into(),
                env: env.for_program(),
                size,
                glyph_width: GlyphWidth::Grapheme,
                on_close: ClosePolicy::LeaveDetached,
            },
            cell_px,
            options: TerminalOptions {
                scrollback_lines: 123,
                scrollback_max_bytes: None,
                grapheme_clustering: true,
                resize_pulls_scrollback: packaged::RESIZE_PULLS_SCROLLBACK,
                kitty_image_storage_limit: 0,
            },
            input: InputConfig {
                kitty_keyboard: true,
                win32_input: false,
            },
            theme: theme.clone(),
            record_to: Some("grabaciones".into()),
            hidden_queries: HiddenQueries::default(),
        };
        let spec = |settings: &Settings| {
            let program = Program::shell(launch(), &env, settings, Path::new("grabaciones"));
            open_spec(program, settings, (size, cell_px), theme.clone())
        };
        assert_eq!(spec(&settings), expected);
        // Los ajustes mandan sobre la carpeta de serie.
        let other = if cfg!(windows) { r"D:\otra" } else { "/otra" };
        settings.recording.directory = Some(AbsolutePath::new(other).unwrap());
        assert_eq!(spec(&settings).record_to, Some(other.into()));
        // Y decir una carpeta no es pedir que se grabe.
        settings.recording.enabled = false;
        assert_eq!(spec(&settings).record_to, None);
    }

    #[test]
    fn el_teclado_de_serie_es_el_mismo_en_los_ajustes_y_en_el_terminal() {
        assert_eq!(
            input_config(InputSettings::default()),
            InputConfig::default()
        );
        for (kitty_keyboard, win32_input) in [(true, false), (false, true)] {
            let settings = InputSettings {
                kitty_keyboard,
                win32_input,
            };
            let config = input_config(settings);
            assert_eq!(config.kitty_keyboard, kitty_keyboard);
            assert_eq!(config.win32_input, win32_input);
        }
    }
}
