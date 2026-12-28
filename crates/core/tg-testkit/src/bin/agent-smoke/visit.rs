//! Un arranque de un agente: abrirlo, esperar su pantalla principal, mandarle algo si
//! toca, y salir o matarlo.
//!
//! **Solo dos funciones escriben en su terminal.** [`Visit::leave`] da los pasos con los
//! que la app le pide que salga, que son dos Ctrl+C, y solo desde su pantalla principal.
//! [`Visit::send`] teclea un mensaje de los de [`messages`](crate::messages), y nada más
//! que esos. A un diálogo no se le contesta nada, ni siquiera un Ctrl+C, porque podría
//! valer como un «no» del usuario: se cierra el terminal, que mata el árbol.
//!
//! Por eso se mira la pantalla antes de cada tecla, y no solo antes de la primera. Queda lo
//! que no se puede evitar: la tecla que ya va de camino cuando se abre el diálogo.
//!
//! Los fotogramas no salen de aquí más que para compararlos (`replies`), y ningún
//! texto de [`Problem`] lleva nada de la pantalla ni lo que diga el terminal de sus
//! fallos, que podría llevarlo.

use std::fmt;
use std::pin::pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::{Context, Poll, Wake, Waker};
use std::thread::{self, Thread};
use std::time::{Duration, Instant};

use tg_agent::{ClosePolicy, ExitRequest, ExitStep, Start, TerminalPlan};
use tg_pty::{CommandSpec, GlyphWidth, SpawnSpec};
use tg_term::{
    HiddenQueries, InProcHost, InProcUpdates, OpenSpec, ProgramExit, TerminalHost, Theme, Updates,
};
use tg_types::{GridSize, SessionState, TerminalId, WaitReason};
use tg_vt::{
    CellPixels, ColorScheme, Frame, InputConfig, InputEvent, Key, KeyAction, KeyEvent, LineRange,
    Modifiers, Palette, PhysicalKey, ProgramState, Rgb, TermEvent, TerminalColors, TerminalOptions,
};

use crate::asked::Asked;
use crate::journal::{Journal, ending};
use crate::messages::{FILE_NAME, Message};
use crate::native::{RESIZE_PULLS_SCROLLBACK, new_host};
use crate::program::{Agent, Screens, Vars, without_home};
use crate::screen::{Dialog, Look, asks, count, first_look, is_blank, is_in, look, outline};

/// El terminal, y su celda en píxeles.
pub const SIZE: GridSize = match GridSize::new(120, 40) {
    Ok(size) => size,
    Err(_) => panic!("no puede ser cero"),
};
const CELL: CellPixels = match CellPixels::new(8, 16) {
    Ok(cell) => cell,
    Err(_) => panic!("no puede ser cero"),
};

/// Lo que tiene que durar una pantalla para creérsela, sea la principal o una en la que no se
/// ve dónde escribir. Una principal que lo cumple podría taparla un diálogo después.
const SETTLE: Duration = Duration::from_secs(1);

/// Lo que se espera, desde que se ve la principal, a que deje de cambiar. Después se da
/// por buena aunque siga.
const RESTLESS: Duration = Duration::from_secs(5);

/// Entre una letra y otra. Codex toma por un pegado las que llegan a menos de 8 ms
/// (`PASTE_BURST_CHAR_INTERVAL`, en `codex-rs/tui/src/bottom_pane/paste_burst.rs` de la
/// etiqueta `rust-v0.180.0`).
const BETWEEN_KEYS: Duration = Duration::from_millis(20);

/// Lo que se espera a que se vea en la pantalla lo que se ha tecleado.
const ECHO_LIMIT: Duration = Duration::from_secs(5);

/// Lo que tiene que llevar viéndose para pulsar Intro. Detrás de un pegado, Codex toma el
/// Intro por un salto de línea durante 120 ms (`PASTE_ENTER_SUPPRESS_WINDOW`, en el mismo
/// archivo), y si el terminal se atasca las letras le pueden llegar juntas.
const BEFORE_ENTER: Duration = Duration::from_millis(500);

/// Lo que se espera a que el terminal acepte una tecla.
const INPUT_LIMIT: Duration = Duration::from_secs(5);

/// Lo que se espera, después de cerrar, a que no quede nadie. `tg-term` se da a sí
/// mismo 20 segundos.
const CLOSE_LIMIT: Duration = Duration::from_secs(25);

/// Cada cuánto se mira si hay que parar.
const POLL: Duration = Duration::from_millis(50);

/// Lo que contesta el terminal a las consultas, si no es lo mismo que en la app.
#[derive(Debug, Clone, Copy, Default)]
pub struct Answers {
    /// Las que no recibe, y a las que no contesta nadie.
    pub hidden: HiddenQueries,
    /// Que hay imágenes de kitty. La app las tiene apagadas, y entonces el núcleo no
    /// contesta a esa consulta: esconderla no cambia lo que ve el programa.
    pub images: bool,
}

/// Lo que se guarda de imágenes si se dice que las hay: lo que trae de serie libghostty.
const IMAGES_LIMIT: u64 = 10_000_000;

/// Los plazos que se pueden elegir.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Waits {
    /// Lo que se espera a la pantalla principal.
    pub arrive: Duration,
    /// Lo que tiene que pasar sin que cuente nada nuevo para dar por acabado un mensaje, o
    /// para medir la memoria.
    pub quiet: Duration,
    /// Lo que se espera como mucho a que acabe con un mensaje.
    pub turn: Duration,
}

/// En qué va con un mensaje.
#[derive(Debug, PartialEq, Eq)]
enum Turn {
    /// Sigue. Si no cuenta nada, hay que volver a mirar a esa hora.
    Wait(Instant),
    /// Cuenta que espera al usuario, y qué.
    Asks(Option<WaitReason>),
    /// Lleva un rato quieto, y no trabaja.
    Rests,
    /// Ha vencido el plazo.
    Late,
}

impl Waits {
    /// En qué va a esa hora con lo que se le mandó en `sent`, si cuenta ese estado y lo último
    /// distinto que contó fue en `changed`.
    fn turn(&self, sent: Instant, changed: Instant, state: SessionState, now: Instant) -> Turn {
        let changed = changed.max(sent);
        let limit = sent + self.turn;
        // Al que acaba justo antes del plazo se le deja su rato. Al que no trabaja, pero no
        // para de contar cosas, tampoco se le espera siempre.
        let (sure, limit, verdict) = match state {
            SessionState::Working => (limit, limit, Turn::Late),
            // Un permiso que ya estaba dado puede pedirse y retirarse solo.
            SessionState::NeedsAnswer { reason } => {
                (changed + SETTLE, limit + self.quiet, Turn::Asks(reason))
            }
            _ => (changed + self.quiet, limit + self.quiet, Turn::Rests),
        };
        if now >= sure {
            verdict
        } else if now >= limit {
            Turn::Late
        } else {
            Turn::Wait(sure.min(limit))
        }
    }
}

/// Lo que ha dado un arranque que ha ido bien.
pub struct Visited {
    pub arrival: Arrival,
    /// Su pantalla principal. No se enseña.
    pub screen: Frame,
    /// Lo que contaba de su estado con OSC 7501, si contaba algo.
    pub state: Option<ProgramState>,
    pub left: Left,
    /// Lo que preguntó.
    pub asked: Arc<Asked>,
}

/// Cómo llegó a su pantalla principal.
#[derive(Debug, Clone, Copy)]
pub struct Arrival {
    /// Lo que tardó en verse, desde que se pidió abrirlo.
    pub after: Duration,
    /// Si la pantalla dejó de cambiar.
    pub still: bool,
}

/// Cómo salió.
#[derive(Debug, Clone, Copy)]
pub struct Left {
    /// Lo que tardó, desde el primer Ctrl+C.
    pub after: Duration,
    /// Cuántos hicieron falta.
    pub presses: u8,
}

/// Dónde se ha quedado.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Opening,
    FirstOutput,
    MainScreen,
    FirstScreen,
    Typing,
    Answering,
    Resting,
    Leaving,
}

impl fmt::Display for Phase {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Opening => "al abrir el terminal",
            Self::FirstOutput => "esperando a que pinte algo",
            Self::MainScreen => "esperando su pantalla principal",
            Self::FirstScreen => "esperando su primera pantalla",
            Self::Typing => "tecleando un mensaje",
            Self::Answering => "esperando a que acabe con un mensaje",
            Self::Resting => "esperando a que se quede quieto",
            Self::Leaving => "esperando a que salga",
        })
    }
}

/// Por qué no ha ido bien.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub phase: Phase,
    pub reason: Reason,
    /// Si después de cerrarlo quedan programas vivos.
    pub leftovers: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reason {
    /// No se pudo abrir: el motivo, sin la carpeta del usuario.
    NotOpened(String),
    /// Venció el plazo. Si pintó algo, su bulto.
    TooLate(Duration, Option<String>),
    /// Venció el plazo sin que un agente del que no se conocen las pantallas contara que
    /// está en reposo. El bulto de lo que pintó.
    NotIdle(Duration, String),
    /// Enseña un diálogo, o cuenta que espera algo.
    Dialog(Dialog),
    /// Lo mismo, y no es de los que enseña un agente sin cuenta al empezar. Su bulto.
    NotFirst(Dialog, String),
    /// Ha llegado a su pantalla principal sin cuenta, y no es de los que empiezan ahí.
    AtMain,
    /// Está en su pantalla principal, y no ha contado nada.
    Mute,
    /// Ha aparecido el archivo que se le iba a pedir.
    FileInTheWay,
    /// Lo que se ha tecleado no aparece, o deja de verse.
    NoEcho,
    /// No se ve dónde escribir, ni un diálogo que se reconozca. El bulto de lo que enseña.
    Lost(String),
    /// No ha contado nada desde que se le mandó un mensaje.
    Silent(Duration),
    /// Ha acabado con el mensaje, y cuenta que con un error.
    Failed,
    /// Sigue trabajando.
    Busy(Duration),
    /// Acabó antes de tiempo.
    Gone(ProgramExit),
    /// No hizo caso de lo que se le pidió para que saliera.
    Stays(Duration),
    /// Salió, y no con el código 0.
    BadExit(ProgramExit),
    /// Falló el terminal.
    Broken,
    /// Lo ha parado el usuario.
    Stopped,
    /// Salió bien, o se le mató a propósito, pero no todo lo que lanzó.
    NotClosed,
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: ", self.phase)?;
        match &self.reason {
            Reason::NotOpened(why) => f.write_str(why),
            Reason::TooLate(limit, None) => write!(f, "nada en {limit:?}"),
            Reason::TooLate(limit, Some(outline)) => {
                write!(
                    f,
                    "en {limit:?} no ha llegado a nada que se reconozca ({outline})"
                )
            }
            Reason::NotIdle(limit, outline) => write!(
                f,
                "en {limit:?} no ha contado con OSC 7501 que esté en reposo ({outline})"
            ),
            Reason::Dialog(dialog) => write!(
                f,
                "enseña algo que tiene que contestar el usuario: {dialog}. No se le ha contestado"
            ),
            Reason::NotFirst(dialog, outline) => write!(
                f,
                "enseña un diálogo, {dialog}, y no es ninguna de las primeras pantallas que se \
                 esperan ({outline}). No se le ha contestado"
            ),
            Reason::AtMain => f.write_str(
                "ha llegado a la principal, y sin cuenta no se llega ahí: puede que le haya \
                 llegado una. No se le ha pulsado nada",
            ),
            Reason::Mute => f.write_str(
                "no ha contado nada con OSC 7501, y así no se le manda ningún mensaje: no se \
                 sabría en qué está",
            ),
            Reason::FileInTheWay => write!(
                f,
                "ha aparecido un `{FILE_NAME}` antes de pedírselo, y ya no se le pide"
            ),
            Reason::NoEcho => {
                f.write_str("lo tecleado no se ve en la pantalla. No se ha pulsado Intro")
            }
            Reason::Lost(outline) => write!(
                f,
                "no se ve dónde se escribe, ni un diálogo que se reconozca ({outline}). No se le \
                 teclea nada más"
            ),
            Reason::Silent(limit) => write!(
                f,
                "no ha contado nada en {limit:?}: no se sabe si lo ha recibido, y no se repite"
            ),
            Reason::Failed => f.write_str("cuenta que ha acabado con un error"),
            Reason::Busy(limit) => {
                write!(f, "sigue trabajando {limit:?} después de mandárselo")
            }
            Reason::Gone(exit) => write!(f, "ha acabado solo, {}", ending(*exit)),
            Reason::Stays(limit) => write!(
                f,
                "sigue vivo {limit:?} después del primer Ctrl+C, y se ha matado"
            ),
            Reason::BadExit(exit) => {
                write!(f, "ha acabado {}, y no con el código 0", ending(*exit))
            }
            Reason::Broken => f.write_str(
                "ha fallado el terminal. No se dice cómo: podría llevar algo de la pantalla",
            ),
            Reason::Stopped => f.write_str("parado con Ctrl+C"),
            Reason::NotClosed => f.write_str("ha acabado, pero no todo lo que lanzó"),
        }?;
        if self.leftovers {
            f.write_str(". DESPUÉS DE CERRARLO QUEDAN PROGRAMAS VIVOS")?;
        }
        Ok(())
    }
}

/// Lo que hace falta para lanzar un agente y para salir de él.
pub struct Launch {
    pub spec: OpenSpec,
    pub exit: ExitRequest,
    pub screens: Screens,
}

impl Launch {
    /// Lo que lanzaría la app para eso, en un terminal que contesta `answers`.
    pub fn new(agent: &Agent, start: Start<'_>, answers: Answers) -> Self {
        let plan = agent.plan(start);
        let env = agent.env(&plan);
        Self::of(plan, env, agent.screens(), answers)
    }

    /// Lo mismo, con ese plan.
    pub fn of(plan: TerminalPlan, env: Vars, screens: Screens, answers: Answers) -> Self {
        Self {
            exit: plan.exit.clone(),
            spec: open_spec(plan, env, answers),
            screens,
        }
    }
}

/// Abre un agente en un terminal, espera su pantalla principal y sale. Cuando vuelve no queda
/// ningún proceso suyo, vaya como vaya; si queda alguno, lo dice el [`Problem`].
///
/// En Linux y en macOS puede quedar uno sin que se diga: el que haya pedido su propia
/// sesión, si ya había acabado quien lo lanzó. Nada dice allí de quién era
/// ([`tg_pty::ClosePolicy::KillTree`]).
pub fn visit(
    launch: Launch,
    journal: &mut Journal<'_>,
    waits: &Waits,
    stop: &AtomicBool,
) -> Result<Visited, Problem> {
    let start = Instant::now();
    let asked = Arc::new(Asked::default());
    let host = new_host(&asked).map_err(not_opened)?;
    let (arrival, screen, state, left) =
        with_agent(&host, launch, journal, start, waits, stop, |visit| {
            let arrival = visit.arrive(start, waits.arrive)?;
            let (screen, state) = (visit.screen.clone(), visit.journal.root());
            Ok((arrival, screen, state, visit.leave()?))
        })?;
    Ok(Visited {
        arrival,
        screen,
        state,
        left,
        asked,
    })
}

/// Abre un agente en ese anfitrión, hace `work` con él y lo cierra, vaya como vaya: lo que
/// siga vivo se mata. Si no se llega a abrir, lo que haya se cierra al soltar el anfitrión,
/// que espera a que acabe.
pub fn with_agent<T>(
    host: &InProcHost,
    launch: Launch,
    journal: &mut Journal<'_>,
    start: Instant,
    waits: &Waits,
    stop: &AtomicBool,
    work: impl FnOnce(&mut Visit<'_, '_>) -> Result<T, Problem>,
) -> Result<T, Problem> {
    let mut visit = Visit::open(host, launch, journal, start, waits.arrive, stop)?;
    let result = work(&mut visit);
    let not_closed = visit.problem(Reason::NotClosed);
    let leftovers = !visit.close();
    match result {
        Ok(done) if !leftovers => Ok(done),
        result => Err(Problem {
            leftovers,
            ..result.err().unwrap_or(not_closed)
        }),
    }
}

fn opening(reason: Reason) -> Problem {
    Problem {
        phase: Phase::Opening,
        reason,
        leftovers: false,
    }
}

pub fn not_opened(why: String) -> Problem {
    opening(Reason::NotOpened(without_home(&why)))
}

/// Todo lo que hace falta para abrirlo: como una sesión de agente de la app, y con los
/// mismos valores que `tg-core` en lo que no dice el plan.
fn open_spec(plan: TerminalPlan, env: Vars, answers: Answers) -> OpenSpec {
    let foreground = Rgb::new(0xe0, 0xe0, 0xe0);
    OpenSpec {
        spawn: SpawnSpec {
            command: CommandSpec::Args {
                program: plan.program,
                args: plan.args,
            },
            cwd: plan.cwd,
            env,
            size: SIZE,
            glyph_width: GlyphWidth::Grapheme,
            on_close: match plan.on_close {
                ClosePolicy::KillTree => tg_pty::ClosePolicy::KillTree,
                ClosePolicy::LeaveDetached => tg_pty::ClosePolicy::LeaveDetached,
            },
        },
        cell_px: CELL,
        options: TerminalOptions {
            scrollback_lines: 1000,
            scrollback_max_bytes: None,
            grapheme_clustering: true,
            resize_pulls_scrollback: RESIZE_PULLS_SCROLLBACK,
            kitty_image_storage_limit: if answers.images { IMAGES_LIMIT } else { 0 },
        },
        input: InputConfig::ALL,
        theme: Theme {
            scheme: ColorScheme::Dark,
            colors: TerminalColors {
                foreground,
                background: Rgb::new(0, 0, 0),
                cursor: foreground,
                // Los fotogramas no llevan los colores de la paleta, solo su número.
                palette: Palette::xterm([foreground; 16]),
            },
        },
        // Nunca: llevaría la pantalla a un archivo.
        record_to: None,
        hidden_queries: answers.hidden,
    }
}

/// Un agente abierto. Hay que cerrarlo ([`close`](Self::close)): soltarlo no lo mata, y el
/// anfitrión, sí.
pub struct Visit<'a, 'j> {
    host: &'a InProcHost,
    id: TerminalId,
    updates: InProcUpdates,
    stop: &'a AtomicBool,
    phase: Phase,
    screen: Frame,
    pub journal: &'a mut Journal<'j>,
    screens: Screens,
    exit_request: ExitRequest,
    exit: Option<ProgramExit>,
    broken: bool,
    ended: bool,
}

impl<'a, 'j> Visit<'a, 'j> {
    /// Lo abre, contando `timeout` desde `start`.
    pub fn open(
        host: &'a InProcHost,
        launch: Launch,
        journal: &'a mut Journal<'j>,
        start: Instant,
        timeout: Duration,
        stop: &'a AtomicBool,
    ) -> Result<Self, Problem> {
        let interrupted = || {
            opening(if stop.load(Ordering::SeqCst) {
                Reason::Stopped
            } else {
                Reason::TooLate(timeout, None)
            })
        };
        let deadline = start + timeout;
        let opened = wait_until(deadline, stop, host.open(launch.spec));
        let id = opened.ok_or_else(interrupted)?;
        let id = id.map_err(|error| not_opened(error.detail().to_owned()))?;
        let attached = wait_until(deadline, stop, host.attach(id));
        let attached = attached.ok_or_else(interrupted)?;
        let (screen, updates) = attached.map_err(|_| opening(Reason::Broken))?;
        Ok(Self {
            host,
            id,
            updates,
            stop,
            phase: Phase::FirstOutput,
            screen,
            journal,
            screens: launch.screens,
            exit_request: launch.exit,
            exit: None,
            broken: false,
            ended: false,
        })
    }

    pub fn problem(&self, reason: Reason) -> Problem {
        Problem {
            phase: self.phase,
            reason,
            leftovers: false,
        }
    }

    /// Dónde está: por lo que se ve, si se conocen sus pantallas, y por lo que cuenta.
    ///
    /// De un agente del que no se conocen, la principal es haber pintado algo que no lleve el
    /// pie de un diálogo, y contar que está en reposo. Uno que no cuente nada no llega nunca, y
    /// se cierra: un diálogo puede no llevar ese pie, y a un diálogo no se le pulsa nada.
    fn look(&self) -> Look {
        let is_idle = self.journal.root() == Some(ProgramState::Idle);
        let seen = match self.screens {
            Screens::Known => look(&self.screen),
            Screens::First => first_look(&self.screen, is_idle),
            Screens::Unknown if is_blank(&self.screen) => Look::Blank,
            Screens::Unknown if asks(&self.screen) => Look::Dialog(Dialog::Other),
            Screens::Unknown if is_idle => Look::Main,
            Screens::Unknown => Look::Unknown,
        };
        match (seen, self.journal.state()) {
            // El que se reconoce dice más que lo que cuenta.
            (Look::Dialog(kind), _) if kind != Dialog::Other => seen,
            (_, SessionState::NeedsAnswer { reason }) => Look::Dialog(Dialog::Told(reason)),
            _ => seen,
        }
    }

    /// Es un error que haya algo que tenga que contestar el usuario: antes de tocar nada.
    fn check_no_dialog(&self) -> Result<(), Problem> {
        match self.look() {
            Look::Dialog(dialog) => Err(self.problem(Reason::Dialog(dialog))),
            _ => Ok(()),
        }
    }

    /// Si está donde se escribe. De un agente del que no se conocen las pantallas solo se sabe
    /// que no enseña ningún diálogo. Es un error que lo haya.
    fn can_type(&self) -> Result<bool, Problem> {
        self.check_no_dialog()?;
        Ok(self.screens != Screens::Known || self.look() == Look::Main)
    }

    /// Espera a que esté donde se escribe, que es lo normal, con lo último que haya pasado. Un
    /// momento como mucho: el que puede tardar en acabar de pintarlo.
    fn wait_for_input_box(&mut self) -> Result<(), Problem> {
        let deadline = Instant::now() + SETTLE;
        self.pause(Duration::ZERO)?;
        while !self.can_type()? {
            if Instant::now() >= deadline {
                return Err(self.problem(Reason::Lost(outline(&self.screen))));
            }
            self.update_before(deadline)?;
            self.check_alive()?;
        }
        Ok(())
    }

    /// Espera la pantalla principal hasta `timeout` después de `start`. Es un error que haya algo
    /// que tenga que contestar el usuario.
    pub fn arrive(&mut self, start: Instant, timeout: Duration) -> Result<Arrival, Problem> {
        match self.stop_somewhere(start, timeout)? {
            (None, arrival) => Ok(arrival),
            (Some(dialog), _) => Err(self.problem(Reason::Dialog(dialog))),
        }
    }

    /// Espera la primera pantalla de un agente sin cuenta: un diálogo de los que enseña entonces
    /// ([`Dialog::is_first_screen`]), que no se contesta, o la principal, que es `None` y no vale
    /// para todos: eso lo mira quien la pide.
    pub fn first_screen(
        &mut self,
        start: Instant,
        timeout: Duration,
    ) -> Result<(Option<Dialog>, Arrival), Problem> {
        let stopped = self.stop_somewhere(start, timeout);
        if self.phase == Phase::MainScreen {
            self.phase = Phase::FirstScreen;
        }
        match stopped {
            Ok((Some(dialog), _)) if !dialog.is_first_screen() => {
                Err(self.problem(Reason::NotFirst(dialog, outline(&self.screen))))
            }
            Ok(stopped) => Ok(stopped),
            Err(problem) => Err(self.problem(problem.reason)),
        }
    }

    /// Espera a que se quede en una pantalla, la principal o un diálogo, hasta `timeout` después
    /// de `start`.
    fn stop_somewhere(
        &mut self,
        start: Instant,
        timeout: Duration,
    ) -> Result<(Option<Dialog>, Arrival), Problem> {
        let mut watch = Watch::new(self.look(), Instant::now());
        loop {
            if self.phase == Phase::FirstOutput && watch.look != Look::Blank {
                self.phase = Phase::MainScreen;
            }
            let now = Instant::now();
            let after = watch.since.saturating_duration_since(start);
            let again = match watch.verdict(now) {
                Verdict::Main { still, .. } => return Ok((None, Arrival { after, still })),
                Verdict::Dialog(dialog) => {
                    let still = now >= watch.changed + SETTLE;
                    return Ok((Some(dialog), Arrival { after, still }));
                }
                Verdict::Wait(until) => until,
            };
            // A una que se está viendo a tiempo se le deja asentarse.
            let deadline = start + timeout;
            let grace = if again.is_some() {
                RESTLESS
            } else {
                Duration::ZERO
            };
            if now >= deadline + grace {
                let outline = (watch.look != Look::Blank).then(|| outline(&self.screen));
                return Err(self.problem(match outline {
                    Some(outline) if self.screens == Screens::Unknown => {
                        Reason::NotIdle(timeout, outline)
                    }
                    outline => Reason::TooLate(timeout, outline),
                }));
            }
            if self.update_before(again.unwrap_or(deadline))? {
                watch.see(self.look(), Instant::now());
            }
            self.check_alive()?;
        }
    }

    /// Teclea ese mensaje como lo haría una persona, espera a que se vea y pulsa Intro. Da
    /// cuándo lo pulsó. En cuanto algo no va como debe no pulsa nada más, y nada de esto se
    /// repite.
    pub fn send(&mut self, message: Message) -> Result<Instant, Problem> {
        self.phase = Phase::Typing;
        self.wait_for_input_box()?;
        let before = count(&self.screen, message.text());
        for letter in message.text().chars() {
            self.press(typed(letter))?;
            self.pause(BETWEEN_KEYS)?;
            // Se puede haber abierto algo que tome la letra siguiente por una respuesta.
            self.wait_for_input_box()?;
        }
        self.wait_for_echo(message.text(), before)?;
        self.press(enter())?;
        self.phase = Phase::Answering;
        Ok(Instant::now())
    }

    /// Espera a que ese texto lleve [`BEFORE_ENTER`] seguido viéndose más veces que `before`, y
    /// sin que se vea otra cosa que el sitio donde se escribe. Si algo lo tapa, el Intro iría a
    /// lo que lo tapa.
    fn wait_for_echo(&mut self, text: &str, before: usize) -> Result<(), Problem> {
        let mut deadline = Instant::now() + ECHO_LIMIT;
        let mut since = None;
        loop {
            let now = Instant::now();
            if self.can_type()? && count(&self.screen, text) > before {
                if now >= *since.get_or_insert(now) + BEFORE_ENTER {
                    return Ok(());
                }
            } else {
                // Ya se veía: si es que se está pintando otra vez, vuelve enseguida.
                if since.take().is_some() {
                    deadline = deadline.min(now + SETTLE);
                }
                if now >= deadline {
                    return Err(self.problem(Reason::NoEcho));
                }
            }
            let until = since.map_or(deadline, |since| since + BEFORE_ENTER);
            self.update_before(until)?;
            self.check_alive()?;
        }
    }

    /// Espera a que acabe con lo que se le mandó en `sent`: que lleve [`Waits::quiet`] sin
    /// contar nada nuevo y sin trabajar. `Some` si lo que hace es esperar al usuario, lo cuente
    /// o solo se vea.
    pub fn settle(&mut self, sent: Instant, waits: &Waits) -> Result<Option<Dialog>, Problem> {
        let reports = self.journal.reports();
        loop {
            let state = self.journal.state();
            let changed = self.journal.changed();
            match waits.turn(sent, changed, state, Instant::now()) {
                Turn::Wait(until) => {
                    self.update_before(until)?;
                    self.check_alive()?;
                }
                Turn::Asks(reason) => return Ok(Some(Dialog::Told(reason))),
                Turn::Late => {
                    return match self.look() {
                        Look::Dialog(dialog) => Ok(Some(dialog)),
                        _ => Err(self.problem(Reason::Busy(waits.turn))),
                    };
                }
                Turn::Rests => {
                    let is_silent = self.journal.reports() == reports;
                    let place = self.wait_for_input_box().map_err(|problem| problem.reason);
                    return match place {
                        Err(Reason::Dialog(dialog)) => Ok(Some(dialog)),
                        Ok(()) | Err(Reason::Lost(_)) if is_silent => {
                            Err(self.problem(Reason::Silent(waits.quiet)))
                        }
                        Ok(()) => Ok(None),
                        Err(reason) => Err(self.problem(reason)),
                    };
                }
            }
        }
    }

    /// Si en su terminal, historial incluido, está ese texto.
    pub fn shows(&mut self, text: &str) -> Result<bool, Problem> {
        let lines: LineRange = self.screen.lines.range();
        let deadline = Instant::now() + INPUT_LIMIT;
        let asked = self.host.scrollback_text(self.id, lines);
        match wait_until(deadline, self.stop, asked) {
            Some(Ok(all)) => Ok(is_in(&all, text)),
            None if self.is_stopped() => Err(self.problem(Reason::Stopped)),
            _ => Err(self.problem(Reason::Broken)),
        }
    }

    /// Espera hasta esa hora sin hacer nada. Es un error que acabe entre tanto.
    pub fn rest_until(&mut self, until: Instant) -> Result<(), Problem> {
        self.phase = Phase::Resting;
        self.pause(until.saturating_duration_since(Instant::now()))
    }

    /// Espera ese tiempo, mirando lo que pase. Aunque sea ninguno, se entera de lo que haya
    /// pasado hasta ahora.
    fn pause(&mut self, time: Duration) -> Result<(), Problem> {
        let until = Instant::now() + time;
        loop {
            self.update_before(until)?;
            self.check_alive()?;
            if Instant::now() >= until {
                return Ok(());
            }
        }
    }

    fn check_alive(&self) -> Result<(), Problem> {
        match self.exit {
            Some(exit) => Err(self.problem(Reason::Gone(exit))),
            None => Ok(()),
        }
    }

    /// Sale con los pasos de su definición: dos Ctrl+C.
    pub fn leave(&mut self) -> Result<Left, Problem> {
        self.phase = Phase::Leaving;
        self.pause(Duration::ZERO)?;
        let ExitRequest { steps, deadline } = self.exit_request.clone();
        let start = Instant::now();
        self.journal
            .section("Al salir, desde el primer Ctrl+C:", start);
        let mut presses = 0;
        let mut failed = None;
        let mut left = None;
        for step in steps {
            match step {
                // Lo que se haya abierto entre tanto no se contesta.
                ExitStep::Press(key) => {
                    self.check_no_dialog()?;
                    match self.press(key) {
                        Ok(()) => presses += 1,
                        Err(problem) if presses == 0 => return Err(problem),
                        // Falla también si acaba de salir con el de antes.
                        Err(problem) => failed = Some(problem),
                    }
                }
                ExitStep::Wait(time) => {
                    left = self.exit_before(Instant::now() + time)?;
                    if left.is_some() {
                        break;
                    }
                }
            }
        }
        if left.is_none() {
            left = self.exit_before(start + deadline)?;
        }
        match left {
            None => Err(failed.unwrap_or(self.problem(Reason::Stays(deadline)))),
            Some((ProgramExit::Code(0), at)) => Ok(Left {
                after: at - start,
                presses,
            }),
            Some((exit, _)) => Err(self.problem(Reason::BadExit(exit))),
        }
    }

    /// Cómo ha acabado el programa y cuándo, si acaba antes de esa hora.
    fn exit_before(
        &mut self,
        deadline: Instant,
    ) -> Result<Option<(ProgramExit, Instant)>, Problem> {
        loop {
            if let Some(exit) = self.exit {
                return Ok(Some((exit, Instant::now())));
            }
            if Instant::now() >= deadline {
                return Ok(None);
            }
            self.update_before(deadline)?;
        }
    }

    /// Le manda una tecla. Solo la usan [`send`](Self::send) y [`leave`](Self::leave).
    fn press(&mut self, key: KeyEvent) -> Result<(), Problem> {
        let deadline = Instant::now() + INPUT_LIMIT;
        let input = self.host.input(self.id, InputEvent::Key(key));
        match wait_until(deadline, self.stop, input) {
            Some(Ok(())) => Ok(()),
            None if self.is_stopped() => Err(self.problem(Reason::Stopped)),
            _ => Err(self.problem(Reason::Broken)),
        }
    }

    fn is_stopped(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }

    /// Espera hasta esa hora a que pase algo, y dice si ha pasado. Es un error que haya
    /// que parar o que falle el terminal.
    fn update_before(&mut self, deadline: Instant) -> Result<bool, Problem> {
        let updated = self.take_update(deadline, self.stop);
        if self.broken {
            return Err(self.problem(Reason::Broken));
        }
        if self.is_stopped() {
            return Err(self.problem(Reason::Stopped));
        }
        Ok(updated)
    }

    fn take_update(&mut self, deadline: Instant, stop: &AtomicBool) -> bool {
        let update = wait_until(deadline, stop, self.updates.next());
        let Some(Some(update)) = update else {
            // Sin más actualizaciones, el terminal ya no existe.
            self.ended |= update.is_some();
            self.broken |= self.ended && self.exit.is_none();
            return false;
        };
        let now = Instant::now();
        for event in update.events {
            if let TermEvent::ProgramStatus(status) = event {
                self.journal.note(&status, now);
            }
        }
        if let Some(frame) = update.frame {
            // Solo falla si se aplica sobre otra pantalla.
            self.broken |= self.screen.apply(frame).is_err();
        }
        if let (None, Some(exit)) = (self.exit, update.exit) {
            self.exit = Some(exit);
            self.journal.end(exit, now);
        }
        self.broken |= update.failure.is_some();
        self.ended |= update.ended;
        true
    }

    /// Cierra el terminal, que mata lo que quede en él, y dice si no ha quedado nada.
    pub fn close(mut self) -> bool {
        let deadline = Instant::now() + CLOSE_LIMIT;
        // Aunque haya que parar, a esto se espera. Con otro Ctrl+C acaba el proceso, y con
        // él el agente (`stop_flag`, en `main.rs`).
        let never = AtomicBool::new(false);
        self.broken = false;
        let closed = wait_until(deadline, &never, self.host.close(self.id));
        while !self.ended && Instant::now() < deadline {
            self.take_update(deadline, &never);
        }
        self.journal.end_section();
        matches!(closed, Some(Ok(()))) && self.ended && !self.broken
    }
}

fn key(key: Key, text: Option<char>) -> KeyEvent {
    KeyEvent {
        key,
        mods: Modifiers::NONE,
        consumed_mods: Modifiers::NONE,
        text: text.map(String::from),
        unshifted: text,
        action: KeyAction::Press,
        physical: None,
    }
}

/// Una letra como la manda la app. Las de los mensajes van sin Mayús, y la que lleva tilde
/// llega como de una tecla muerta: el texto solo.
fn typed(letter: char) -> KeyEvent {
    if letter.is_ascii() {
        return key(Key::Char(letter), Some(letter));
    }
    KeyEvent {
        unshifted: None,
        physical: Some(PhysicalKey { vk: 0, scan: 0 }),
        ..key(Key::Unidentified, Some(letter))
    }
}

fn enter() -> KeyEvent {
    key(Key::Enter, None)
}

/// Lo que se ve, y desde cuándo.
struct Watch {
    look: Look,
    since: Instant,
    /// La última vez que cambió la pantalla, aunque siga siendo la misma.
    changed: Instant,
}

/// Qué hacer con lo que se ve.
#[derive(Debug, PartialEq, Eq)]
enum Verdict {
    /// Es la pantalla principal, desde esa hora.
    Main { since: Instant, still: bool },
    /// Es un diálogo.
    Dialog(Dialog),
    /// Nada todavía. Si no cambia, hay que volver a mirar a esa hora.
    Wait(Option<Instant>),
}

impl Watch {
    fn new(look: Look, now: Instant) -> Self {
        Self {
            look,
            since: now,
            changed: now,
        }
    }

    /// Ha cambiado la pantalla.
    fn see(&mut self, look: Look, now: Instant) {
        if look != self.look {
            self.look = look;
            self.since = now;
        }
        self.changed = now;
    }

    fn verdict(&self, now: Instant) -> Verdict {
        match self.look {
            Look::Blank | Look::Unknown => Verdict::Wait(None),
            Look::Dialog(dialog) => {
                let sure = self.since + SETTLE;
                if now < sure {
                    Verdict::Wait(Some(sure))
                } else {
                    Verdict::Dialog(dialog)
                }
            }
            Look::Main => {
                // `changed` nunca es antes que `since`.
                let still = self.changed + SETTLE;
                let sure = still.min(self.since + RESTLESS);
                if now < sure {
                    Verdict::Wait(Some(sure))
                } else {
                    Verdict::Main {
                        since: self.since,
                        still: now >= still,
                    }
                }
            }
        }
    }
}

struct Unpark(Thread);

impl Wake for Unpark {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
}

/// Lo que da `future`, si acaba antes de esa hora y nadie manda parar. Los de `tg-term`
/// no necesitan ningún runtime.
fn wait_until<T>(
    deadline: Instant,
    stop: &AtomicBool,
    future: impl Future<Output = T>,
) -> Option<T> {
    let waker = Waker::from(Arc::new(Unpark(thread::current())));
    let mut context = Context::from_waker(&waker);
    let mut future = pin!(future);
    loop {
        if let Poll::Ready(value) = future.as_mut().poll(&mut context) {
            return Some(value);
        }
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() || stop.load(Ordering::SeqCst) {
            return None;
        }
        thread::park_timeout(left.min(POLL));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TRUST: Look = Look::Dialog(Dialog::Trust);

    /// Lo que se decide en cada momento, en milisegundos, si se ve eso.
    fn verdicts(seen: &[(u64, Look)], asked: &[u64]) -> Vec<Option<(bool, u64)>> {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut watch = Watch::new(Look::Blank, start);
        let mut seen = seen.iter().peekable();
        let mut verdicts = Vec::new();
        for &ms in asked {
            while let Some((when, look)) = seen.next_if(|(when, _)| *when <= ms) {
                watch.see(*look, at(*when));
            }
            verdicts.push(match watch.verdict(at(ms)) {
                Verdict::Main { since, still } => {
                    let since = since.duration_since(start).as_millis();
                    Some((still, since.try_into().unwrap()))
                }
                Verdict::Dialog(dialog) => {
                    assert_eq!(dialog, Dialog::Trust);
                    None
                }
                Verdict::Wait(again) => {
                    // Volver a mirar tiene que servir de algo.
                    assert!(again.is_none_or(|again| again > at(ms)));
                    Some((false, u64::MAX))
                }
            });
        }
        verdicts
    }

    const WAIT: Option<(bool, u64)> = Some((false, u64::MAX));

    #[test]
    fn la_principal_vale_cuando_dura_y_cuenta_desde_que_se_vio() {
        let main = [(100, Look::Unknown), (500, Look::Main)];
        let expected = [WAIT, WAIT, WAIT, Some((true, 500))];
        assert_eq!(verdicts(&main, &[0, 400, 1499, 1500]), expected);
        // Se sigue pintando: se espera a que pare, y el tiempo es el del principio.
        let painting = [(500, Look::Main), (900, Look::Main), (1400, Look::Main)];
        let expected = [WAIT, WAIT, Some((true, 500))];
        assert_eq!(verdicts(&painting, &[1500, 2399, 2400]), expected);
        // Si no para nunca, no se espera más.
        let endless: Vec<_> = (1..100).map(|n| (n * 100, Look::Main)).collect();
        let expected = [WAIT, Some((false, 100))];
        assert_eq!(verdicts(&endless, &[5099, 5100]), expected);
    }

    #[test]
    fn lo_que_se_ve_un_momento_no_cuenta() {
        // La principal, un diálogo que la tapa, y otra vez la principal.
        let seen = [(0, Look::Main), (800, TRUST), (1700, Look::Main)];
        let expected = [WAIT, WAIT, WAIT, Some((true, 1700))];
        assert_eq!(verdicts(&seen, &[1000, 1799, 2699, 2700]), expected);
        // Un diálogo que se queda, aunque se mueva algo en él.
        let seen = [(0, Look::Main), (800, TRUST), (1700, TRUST)];
        assert_eq!(verdicts(&seen, &[1799, 1800]), [WAIT, None]);
        let seen = [(100, Look::Unknown)];
        assert_eq!(verdicts(&seen, &[60_000]), [WAIT]);
    }

    /// Con 10 s para acabar y 3 s de quietud: en qué va a cada hora, en milisegundos desde que
    /// se le mandó, si cuenta ese estado desde `changed`.
    #[test]
    fn se_sabe_cuando_ha_acabado_con_un_mensaje() {
        let sent = Instant::now();
        let at = |ms| sent + Duration::from_millis(ms);
        let waits = Waits {
            arrive: Duration::ZERO,
            quiet: Duration::from_secs(3),
            turn: Duration::from_secs(10),
        };
        let done = SessionState::ReadyForReview { failed: false };
        let reason = Some(WaitReason::Permission);
        let asks = SessionState::NeedsAnswer { reason };
        let wait = |ms| Turn::Wait(at(ms));
        for (state, changed, now, expected) in [
            // El que trabaja tiene hasta el plazo, y ni un momento más.
            (SessionState::Working, 200, 9_999, wait(10_000)),
            (SessionState::Working, 9_999, 10_000, Turn::Late),
            // El que ha acabado, cuando lleva su rato quieto.
            (done, 200, 3_199, wait(3_200)),
            (done, 200, 3_200, Turn::Rests),
            (SessionState::Idle, 200, 3_200, Turn::Rests),
            // También si acaba justo antes del plazo.
            (done, 9_900, 12_899, wait(12_900)),
            (done, 9_900, 12_900, Turn::Rests),
            // El que no para de contar cosas, un rato después.
            (done, 12_900, 12_999, wait(13_000)),
            (done, 12_900, 13_000, Turn::Late),
            // Un permiso se cree cuando dura un segundo.
            (asks, 200, 1_199, wait(1_200)),
            (asks, 200, 1_200, Turn::Asks(reason)),
            (asks, 9_900, 10_900, Turn::Asks(reason)),
        ] {
            let turn = waits.turn(sent, at(changed), state, at(now));
            assert_eq!(turn, expected, "{state:?}, {changed}, {now}");
        }
        // Lo que contara antes de mandárselo no cuenta.
        let now = at(1000);
        let turn = waits.turn(now, sent, SessionState::Idle, now);
        assert_eq!(turn, wait(4000));
    }

    /// Ningún motivo lleva texto de fuera, salvo el de no poder abrirlo.
    #[test]
    fn cada_problema_se_dice_con_su_fase() {
        let problem = |phase, reason| Problem {
            phase,
            reason,
            leftovers: false,
        };
        let code = |code| ProgramExit::Code(code);
        for (phase, reason, expected) in [
            (
                Phase::Opening,
                Reason::NotOpened("no hay".to_owned()),
                "al abrir el terminal: no hay",
            ),
            (
                Phase::FirstOutput,
                Reason::Gone(code(-1_073_741_510)),
                "esperando a que pinte algo: ha acabado solo, con el código 0xC000013A",
            ),
            (
                Phase::Leaving,
                Reason::BadExit(ProgramExit::Signal(15)),
                "esperando a que salga: ha acabado por la señal 15, y no con el código 0",
            ),
            (
                Phase::Answering,
                Reason::Dialog(Dialog::Told(Some(WaitReason::Question))),
                "esperando a que acabe con un mensaje: enseña algo que tiene que contestar el \
                 usuario: cuenta que espera una respuesta. No se le ha contestado",
            ),
            (
                Phase::MainScreen,
                Reason::Stopped,
                "esperando su pantalla principal: parado con Ctrl+C",
            ),
        ] {
            assert_eq!(problem(phase, reason).to_string(), expected);
        }
        let mut left = problem(Phase::Leaving, Reason::NotClosed);
        left.leftovers = true;
        assert_eq!(
            left.to_string(),
            "esperando a que salga: ha acabado, pero no todo lo que lanzó. DESPUÉS DE CERRARLO \
             QUEDAN PROGRAMAS VIVOS"
        );
    }
}
