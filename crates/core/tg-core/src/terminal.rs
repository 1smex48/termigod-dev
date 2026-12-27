//! Un terminal visto desde el núcleo: la tarea que lo abre y cumple sus órdenes,
//! y la que lleva lo que pasa en él a cada suscriptor.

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
use tokio::time::timeout;

use crate::env::Env;
use crate::mailbox::{Sink, Subscribers};
use crate::shells::Launch;
use crate::{Error, Event, OpenTerminal, Request, packaged};

/// La paciencia de serie: la que se tiene con el que se está abriendo, para abrir
/// el siguiente, y con todos al cambiar el tema. Lo normal son milisegundos.
pub(crate) const PATIENCE: Duration = Duration::from_secs(5);

/// Lo que usan todas las tareas.
///
/// **El orden de los campos es el de cerrar**: primero el anfitrión, que cierra
/// los terminales y espera, y al final los suscriptores, que reciben entonces su
/// último evento.
pub(crate) struct Shared<H> {
    /// Los terminales, o por qué no puede haberlos.
    pub(crate) host: Result<H, String>,
    pub(crate) env: Arc<Env>,
    pub(crate) theme: watch::Sender<Theme>,
    /// Dónde se graba si los ajustes no dicen otro sitio.
    pub(crate) recordings_dir: PathBuf,
    /// Se abre de uno en uno. En macOS, dos programas que nacen en el mismo
    /// instante pueden dejar parado a quien los lanza (nota 0003, «paquete P15»),
    /// y en Windows, con muchos a la vez alguno nace sordo (nota 0009, punto 11).
    pub(crate) turn: Semaphore,
    /// Lo que se espera a un terminal antes de atender a los demás.
    pub(crate) patience: Duration,
    pub(crate) subscribers: Subscribers,
}

/// Lo que se le pide a un terminal.
pub(crate) enum Order {
    /// Alguien más mira.
    Watch(Arc<Sink>),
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
            Self::Watch(_) | Self::Close => None,
            Self::Input(_) => Some(Request::Input(id)),
            Self::Scroll(_) => Some(Request::Scroll(id)),
            Self::ReadText(_) => Some(Request::ReadText(id)),
            Self::Resize(..) => Some(Request::Resize(id)),
        }
    }
}

/// Abre un terminal y cumple sus órdenes hasta que se cierra.
pub(crate) async fn run<H: TerminalHost>(
    shared: Arc<Shared<H>>,
    open: OpenTerminal,
    settings: Arc<LoadedSettings>,
    mut orders: UnboundedReceiver<Order>,
) {
    let id = open.terminal;
    match open_in(&shared, open, &settings.settings).await {
        Ok((host, inside)) => serve(&shared, host, id, inside, &mut orders).await,
        Err(detail) => shared.subscribers.error(Request::Open(id), detail, true),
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

/// Abre el terminal en el anfitrión, y da el número que tiene allí.
async fn open_in<'a, H: TerminalHost>(
    shared: &'a Shared<H>,
    open: OpenTerminal,
    settings: &Settings,
) -> Result<(&'a H, TerminalId), String> {
    let host = shared.host.as_ref().map_err(Clone::clone)?;
    let (env, shell) = (Arc::clone(&shared.env), settings.shell.clone());
    let launch = tokio::task::spawn_blocking(move || {
        Launch::find(&env, open.shell, shell.as_ref(), open.cwd)
    });
    let launch = launch.await.map_err(|error| error.to_string())??;
    let turn = shared.turn.acquire().await;
    let theme = shared.theme.borrow().clone();
    let spec = open_spec(
        launch,
        &shared.env,
        settings,
        &shared.recordings_dir,
        (open.size, open.cell_px),
        theme.clone(),
    );
    let mut opening = pin!(host.open(spec));
    let opened = match timeout(shared.patience, &mut opening).await {
        Ok(opened) => opened,
        Err(_) => {
            drop(turn);
            opening.await
        }
    };
    let inside = opened.map_err(|error| error.detail().to_owned())?;
    // Un cambio de tema solo llega a los que ya están abiertos: si ha habido uno
    // mientras tanto, se repite.
    if *shared.theme.borrow() != theme {
        shared.theme.send_modify(|_| ());
    }
    Ok((host, inside))
}

/// Todo lo que se le da al anfitrión para abrir un terminal: el único sitio en
/// el que se decide. Lo que haya que pasar de los ajustes a un terminal nuevo va
/// aquí.
fn open_spec(
    launch: Launch,
    env: &Env,
    settings: &Settings,
    recordings_dir: &Path,
    (size, cell_px): (GridSize, CellPixels),
    theme: Theme,
) -> OpenSpec {
    let recording = &settings.recording;
    let chosen = recording.directory.as_ref();
    let folder = chosen.map_or(recordings_dir, |directory| directory.as_path());
    OpenSpec {
        spawn: SpawnSpec {
            command: CommandSpec::Args {
                program: launch.program,
                args: launch.args.into_iter().map(Into::into).collect(),
            },
            cwd: launch.cwd,
            env: env.for_program(),
            size,
            // Tienen que medir igual los glifos: va con `grapheme_clustering`.
            glyph_width: GlyphWidth::Grapheme,
            // Es un terminal de usuario: lo que se haya lanzado suelto sigue vivo.
            on_close: ClosePolicy::LeaveDetached,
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
        record_to: recording.enabled.then(|| folder.to_owned()),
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
    // Los que ya tienen su pantalla.
    let watching = Subscribers::default();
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
                    tokio::spawn(carry(sink, id, taken, updates));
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
        // Nunca llega un valor: acaba al soltarse el evento.
        let _ = taken.await;
        if sink.is_abandoned() {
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
            let folder = Path::new("grabaciones");
            let cells = (size, cell_px);
            open_spec(launch(), &env, settings, folder, cells, theme.clone())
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
