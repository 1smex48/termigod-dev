//! `agent-smoke`: lanza un agente de verdad dentro del terminal de Termigod, sin ventana,
//! espera su pantalla principal y sale, midiendo. No le manda ningún mensaje, salvo que se
//! le pida `--status`.
//!
//! Se compila solo con la feature `agent-smoke`, que es la que trae el terminal:
//!
//! ```text
//! cargo run -p tg-testkit --features agent-smoke --bin agent-smoke
//! ```
//!
//! Usa el agente instalado, con la cuenta de quien lo lanza. Por eso **no se
//! ejecuta en CI ni en ningún test**: los suyos ponen `fake-agent` en su lugar. Y por
//! eso hay cosas que no hace nunca ([`HELP`]): lo que se le manda está en [`visit`] y
//! en [`messages`], y lo que se mira de él, en [`screen`], [`replies`] y [`journal`]. Lo
//! decidido y lo medido está en la nota 0003, «Decisiones (2026-12-25), paquete P25», y en
//! la 0015, «Decisiones (2026-12-26), paquete P38».
//!
//! `--first-screen` es lo contrario: solo va en un CI, y lanza el agente sin ninguna cuenta
//! ([`first`]). Está en la nota 0015, «Decisiones (2026-12-28), paquete P49».

mod asked;
#[cfg(test)]
mod faults;
mod first;
mod home;
mod journal;
mod memory;
mod messages;
mod native;
mod program;
mod replies;
mod screen;
mod status;
mod visit;

use std::env;
use std::ffi::OsString;
use std::fmt;
use std::io::{self, Write};
use std::panic::{self, PanicHookInfo};
use std::path::{self, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::asked::{QUERIES, Query};
use crate::journal::Journal;
use crate::program::{Agent, without_home};
use crate::replies::{Shown, blame, changes, listed};
use crate::visit::{Answers, Launch, Problem, SIZE, Visited, Waits, visit};
use signal_hook::consts::TERM_SIGNALS;
use signal_hook::flag;
use tg_agent::{Previous, Start};

const HELP: &str = "\
Uso: agent-smoke [--agent NOMBRE] [--folder RUTA]
                 [--status | --memory | --replies | --resume]
                 [--timeout SEGUNDOS] [--quiet SEGUNDOS] [--turn SEGUNDOS]
     agent-smoke --first-screen [--agent NOMBRE] [--timeout SEGUNDOS]

Lanza un agente, el que haya en el PATH, dentro del terminal de Termigod, sin
ventana, con los argumentos con los que lo lanza la app. Espera su pantalla
principal, sale con dos Ctrl+C y dice cuánto ha tardado y en qué estado ha contado
que estaba.

Usa la cuenta de quien lo lanza. Sin `--status` no manda ningún mensaje, y no gasta
nada de ella. A un diálogo no le contesta nunca: si sale uno, dice de qué clase es
y lo cierra. No lee su configuración ni sus credenciales, y no enseña ni guarda
nada de su pantalla ni de lo que escriba. Para probarlo no se le deja actualizarse.

  --agent NOMBRE      claude-code, codex u opencode. De serie, claude-code.
  --folder RUTA       En qué carpeta se lanza. De serie, la raíz del repositorio.
  --status            MANDA DOS MENSAJES, Y GASTA DEL PLAN DE LA CUENTA: «di hola» y
                      «crea un archivo vacío llamado vacio-termigod.txt». Solo con
                      permiso expreso de su dueño, para ese agente y ese día.
                      Apunta lo que cuenta con OSC 7501 al arrancar y con cada uno.
                      Si pide permiso no le contesta. Después lo mata, borra el
                      archivo si lo ha creado vacío, y mira si se puede seguir la
                      conversación, sin mandar nada más. Si algo va mal no repite
                      ningún mensaje. Si el archivo ya está, no lanza nada.
  --memory            Lanza tres a la vez, espera a que estén quietos y dice la
                      memoria de cada uno con todo lo que haya lanzado.
  --resume            Sigue la última conversación de la carpeta, sin mandar nada.
                      Donde no hay ninguna, enseña qué hace el agente.
  --replies           Lo lanza siete veces, y dice qué cambia en la pantalla según
                      lo que le conteste el terminal: una tal cual, una
                      escondiéndole cada una de las cuatro consultas que se
                      pueden esconder, una diciéndole que hay imágenes (la app las
                      tiene apagadas y no contesta), y otra tal cual. Lo que ya
                      cambia entre las dos iguales no cuenta, y lo que cambia en
                      más de una se dice aparte: puede cambiar solo, como un
                      consejo al azar.
  --first-screen      Solo en un CI, y sin ninguna cuenta: hasta su primera pantalla.
                      Vale que pida el tema, la confianza en la carpeta o iniciar
                      sesión; no le contesta, y cierra el terminal. La principal
                      solo vale en opencode, que empieza ahí, y sale de ella; en
                      los otros dos es un fallo, porque sin cuenta no se llega. Lo
                      lanza en una carpeta vacía, con otra vacía como la del usuario
                      y sin más variables de entorno que las del sistema. Al acabar
                      borra las dos.
  --timeout SEGUNDOS  Lo que espera a esa pantalla en cada arranque, de 1 a 600. De
                      serie, 60.
  --quiet SEGUNDOS    Con `--status`, lo que tiene que pasar sin que cuente nada
                      nuevo para dar por acabado un mensaje; con `--memory`, para
                      medir. De 1 a 600. De serie, 90.
  --turn SEGUNDOS     Con `--status`, lo que espera como mucho a que acabe con un
                      mensaje, de 1 a 600. De serie, 300.
  --help              Esta ayuda.

Ctrl+C lo para y cierra lo que tenga abierto. Otro Ctrl+C lo para en el acto.

Código de salida:
  0  Todos los arranques han llegado y han salido bien. Con `--replies`, también
     si algo cambia, y con `--status`, si se ha podido mirar todo, sea cual sea la
     respuesta.
  1  Alguno no. Dice en qué se quedó.
  2  Los argumentos no valen.
";

/// Lo que se avisa si tarda más en salir (nota 0003, «Decisiones (2026-12-18)»,
/// punto 2): el plazo de la app tendría que revisarse.
const SLOW_LEAVE: Duration = Duration::from_secs(2);

/// Lo que se pide en la línea de órdenes.
#[derive(Debug, PartialEq, Eq)]
enum Request {
    Help,
    Run(Options),
    /// `--first-screen`, con el nombre del agente.
    FirstScreen(String, Waits),
}

#[derive(Debug, PartialEq, Eq)]
struct Options {
    /// Uno de los de [`program::names`].
    agent: String,
    folder: PathBuf,
    mode: Mode,
    waits: Waits,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// Un arranque, sin más.
    Start,
    Status,
    Memory,
    Replies,
    Resume,
}

/// Las opciones que cambian lo que se hace. Va una como mucho.
const MODES: [(&str, Mode); 4] = [
    ("--status", Mode::Status),
    ("--memory", Mode::Memory),
    ("--replies", Mode::Replies),
    ("--resume", Mode::Resume),
];

/// La que no usa ninguna cuenta. Va sola: ni con las de [`MODES`] ni con `--folder`.
const FIRST_SCREEN: &str = "--first-screen";

fn parse(mut args: impl Iterator<Item = OsString>) -> Result<Request, String> {
    let names = program::names()?;
    let mut agent = None;
    let mut folder = None;
    let mut modes = [false; MODES.len()];
    let mut is_first_screen = false;
    let (mut timeout, mut quiet, mut turn) = (None, None, None);
    while let Some(arg) = args.next() {
        let mut seconds = |place: &mut Option<Duration>| {
            let name = arg.display();
            let missing = || format!("a `{name}` le faltan los segundos");
            let seconds = args.next().ok_or_else(missing)?;
            let seconds = seconds.to_str().and_then(|text| text.parse().ok());
            let seconds = seconds
                .filter(|seconds| (1..=600).contains(seconds))
                .ok_or_else(|| format!("los segundos de `{name}` van de 1 a 600"))?;
            Ok::<_, String>(place.replace(Duration::from_secs(seconds)).is_some())
        };
        let again = if arg == "--help" {
            return Ok(Request::Help);
        } else if let Some(mode) = MODES.iter().position(|(name, _)| arg == *name) {
            std::mem::replace(&mut modes[mode], true)
        } else if arg == FIRST_SCREEN {
            std::mem::replace(&mut is_first_screen, true)
        } else if arg == "--timeout" {
            seconds(&mut timeout)?
        } else if arg == "--quiet" {
            seconds(&mut quiet)?
        } else if arg == "--turn" {
            seconds(&mut turn)?
        } else if arg == "--agent" {
            let name = args.next().ok_or("a `--agent` le falta el nombre")?;
            let name = names
                .iter()
                .find(|known| name == known.as_str())
                .ok_or_else(|| {
                    let known = names.join(", ");
                    format!("no hay ningún agente «{}»: están {known}", name.display())
                })?;
            agent.replace(name).is_some()
        } else if arg == "--folder" {
            let path = args.next().ok_or("a `--folder` le falta la ruta")?;
            // Escrita como la escribe el sistema: Codex y opencode buscan la conversación por
            // la ruta entera de la carpeta.
            let path = path::absolute(path).ok().filter(|path| path.is_dir());
            let path = path.ok_or("la carpeta de `--folder` no está, o no es una carpeta")?;
            folder.replace(path).is_some()
        } else {
            return Err(format!("no se entiende «{}»", arg.display()));
        };
        if again {
            return Err(format!("`{}` va una sola vez", arg.display()));
        }
    }
    let mut asked = MODES.iter().zip(modes).filter(|(_, is_asked)| *is_asked);
    let mode = asked.next().map(|(mode, _)| *mode);
    if let (Some((one, _)), Some(((other, _), _))) = (mode, asked.next()) {
        return Err(format!("`{one}` y `{other}` no van juntos"));
    }
    if is_first_screen {
        let other = mode.map(|(name, _)| name);
        if let Some(other) = other.or(folder.is_some().then_some("--folder")) {
            return Err(format!("`{other}` no va con `{FIRST_SCREEN}`"));
        }
    }
    let mode = mode.map_or(Mode::Start, |(_, mode)| mode);
    if quiet.is_some() && !matches!(mode, Mode::Status | Mode::Memory) {
        return Err("`--quiet` va con `--status` o con `--memory`".to_owned());
    }
    if turn.is_some() && mode != Mode::Status {
        return Err("`--turn` va con `--status`".to_owned());
    }
    let first = names.first().ok_or("no hay ningún agente")?;
    let or_seconds =
        |given: Option<Duration>, seconds| given.unwrap_or(Duration::from_secs(seconds));
    let agent = agent.unwrap_or(first).clone();
    let waits = Waits {
        arrive: or_seconds(timeout, 60),
        quiet: or_seconds(quiet, 90),
        turn: or_seconds(turn, 300),
    };
    if is_first_screen {
        return Ok(Request::FirstScreen(agent, waits));
    }
    Ok(Request::Run(Options {
        agent,
        folder: folder.unwrap_or_else(|| program::root().to_owned()),
        mode,
        waits,
    }))
}

fn main() -> ExitCode {
    panic::set_hook(Box::new(|info| eprintln!("{}", crash_notice(info))));
    let request = match parse(env::args_os().skip(1)) {
        Err(problem) => {
            eprint!("agent-smoke: {problem}\n\n{HELP}");
            return ExitCode::from(2);
        }
        Ok(request) => request,
    };
    let out = &mut io::stdout();
    let result = stop_flag().and_then(|stop| match request {
        Request::Run(options) => {
            let waits = options.waits;
            let stop = &stop;
            Smoke { out, waits, stop }.run(&options)
        }
        Request::FirstScreen(agent, waits) => first::run(&agent, &waits, out, &stop),
        Request::Help => write!(out, "{HELP}").map(|()| true),
    });
    match result {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(error) => {
            eprintln!("agent-smoke: {error}");
            ExitCode::from(1)
        }
    }
}

/// Lo que se dice de un pánico: dónde ha sido. Su mensaje no, porque puede llevar dentro
/// lo que tenía delante. El sitio puede ser un archivo de otro crate, que está en la
/// carpeta del usuario.
fn crash_notice(info: &PanicHookInfo<'_>) -> String {
    let place = info
        .location()
        .map(|place| without_home(&place.to_string()));
    let place = place.as_deref().unwrap_or("un sitio que no se sabe");
    format!("agent-smoke: ha fallado el propio programa, en {place}")
}

/// La marca que pone el primer Ctrl+C. El segundo acaba el proceso en el acto, y con él
/// el agente. En Windows muere el árbol entero, que está en un job. En Linux y en macOS
/// mueren el agente y lo que esté en primer plano, si hace caso de SIGHUP, y lo demás que
/// haya lanzado puede seguir vivo (`ClosePolicy::KillTree`, en `tg-pty`).
fn stop_flag() -> io::Result<Arc<AtomicBool>> {
    let stop = Arc::new(AtomicBool::new(false));
    for &signal in TERM_SIGNALS {
        // En este orden: la primera señal encuentra la marca sin poner.
        flag::register_conditional_shutdown(signal, 1, Arc::clone(&stop))?;
        flag::register(signal, Arc::clone(&stop))?;
    }
    Ok(stop)
}

/// Una ejecución: escribe el informe y dice si todo ha ido bien.
struct Smoke<'a, W> {
    out: &'a mut W,
    waits: Waits,
    stop: &'a AtomicBool,
}

impl<W: Write> Smoke<'_, W> {
    fn run(&mut self, options: &Options) -> io::Result<bool> {
        let agent = match Agent::find(&options.agent, options.folder.clone(), self.stop) {
            Ok(agent) => agent,
            Err(problem) => {
                writeln!(self.out, "FALLA al buscar {problem}")?;
                return Ok(false);
            }
        };
        let (cols, rows) = (SIZE.cols(), SIZE.rows());
        writeln!(self.out, "{agent}, en un terminal de {cols}x{rows}")?;
        let good = match options.mode {
            Mode::Start => self.once(&agent, Start::New),
            Mode::Resume => self.once(&agent, last_one()),
            Mode::Replies => self.replies(&agent),
            Mode::Status => status::run(&agent, &self.waits, self.out, self.stop),
            Mode::Memory => memory::run(&agent, &self.waits, self.out, self.stop),
        }?;
        if self.stop.load(Ordering::SeqCst) {
            return Ok(good);
        }
        if let Some(version) = agent.other_version() {
            writeln!(
                self.out,
                "AVISO: la versión ha cambiado mientras tanto. Ahora es{version}"
            )?;
        } else if options.mode == Mode::Status {
            writeln!(self.out, "La versión no ha cambiado")?;
        }
        Ok(good)
    }

    /// Un solo arranque, y lo que cuenta y pregunta en él.
    fn once(&mut self, agent: &Agent, start: Start<'_>) -> io::Result<bool> {
        let now = Instant::now();
        let mut journal = Journal::new(&mut *self.out, now);
        journal.section("Lo que cuenta con OSC 7501, desde que se lanza:", now);
        let launch = Launch::new(agent, start, Answers::default());
        let visited = visit(launch, &mut journal, &self.waits, self.stop);
        drop(journal);
        let Some(visited) = self.tell("Arranque", visited)? else {
            return Ok(false);
        };
        let asks = QUERIES.iter().map(|&query| {
            let asks = if visited.asked.has(query) {
                "sí"
            } else {
                "no"
            };
            format!("{}: {asks}", query.name())
        });
        let asks: Vec<String> = asks.collect();
        writeln!(self.out, "Lo que pregunta al terminal: {}", asks.join("; "))?;
        Ok(true)
    }

    /// Un arranque de `--replies`. `None` si ha ido mal.
    fn visit(
        &mut self,
        agent: &Agent,
        name: impl fmt::Display,
        answers: Answers,
    ) -> io::Result<Option<Visited>> {
        let mut journal = Journal::silent(Instant::now());
        let launch = Launch::new(agent, Start::New, answers);
        let visited = visit(launch, &mut journal, &self.waits, self.stop);
        self.tell(name, visited)
    }

    /// Una línea que dice cómo ha ido un arranque. `None` si ha ido mal.
    fn tell(
        &mut self,
        name: impl fmt::Display,
        visited: Result<Visited, Problem>,
    ) -> io::Result<Option<Visited>> {
        let visited = match visited {
            Ok(visited) => visited,
            Err(problem) => {
                writeln!(self.out, "{name}: FALLA {problem}")?;
                return Ok(None);
            }
        };
        let (arrival, left) = (visited.arrival, visited.left);
        writeln!(
            self.out,
            "{name}: llega a su pantalla principal en {} ms y sale en {} ms, con {} \
             Ctrl+C{}{}",
            arrival.after.as_millis(),
            left.after.as_millis(),
            left.presses,
            if arrival.still {
                ""
            } else {
                ". La pantalla no ha dejado de cambiar"
            },
            if left.after > SLOW_LEAVE {
                ". AVISO: tarda más de 2 s en salir, y el plazo de la app es de 3 (nota 0003)"
            } else {
                ""
            },
        )?;
        Ok(Some(visited))
    }

    /// Los siete arranques. A la primera que falle se para: sin las dos de referencia no
    /// hay con qué comparar, y no se lanza el agente para nada.
    fn replies(&mut self, agent: &Agent) -> io::Result<bool> {
        let trials = trials();
        let total = trials.len() + 2;
        let as_is = |number: usize| format!("{number} de {total}, tal cual");
        let Some(first) = self.visit(agent, as_is(1), Answers::default())? else {
            return Ok(false);
        };
        let mut visits = Vec::new();
        for (number, trial) in (2..).zip(&trials) {
            let name = format!("{number} de {total}, {}", trial.name);
            let Some(visited) = self.visit(agent, name, trial.answers)? else {
                return Ok(false);
            };
            visits.push(visited);
        }
        let Some(last) = self.visit(agent, as_is(total), Answers::default())? else {
            return Ok(false);
        };
        let compare = |visited| changes(shown(&first), shown(visited));
        let noise = compare(&last);
        let blamed = blame(visits.iter().map(compare).collect(), &noise);
        writeln!(
            self.out,
            "Entre los dos tal cual cambia: {}",
            listed(&noise)
        )?;
        writeln!(
            self.out,
            "En más de uno de los demás, y puede que solo: {}",
            listed(&blamed.shared)
        )?;
        writeln!(self.out, "Quitando eso, cambia:")?;
        for ((trial, visited), changes) in trials.iter().zip(&visits).zip(&blamed.alone) {
            let asks = if visited.asked.has(trial.query) {
                ""
            } else {
                ". No lo pregunta"
            };
            writeln!(self.out, "  {}: {}{asks}", trial.name, listed(changes))?;
        }
        Ok(true)
    }
}

/// La última conversación de la carpeta. No se sabe si hay alguna.
fn last_one() -> Start<'static> {
    Start::Resume(Previous {
        conversation: None,
        own_folder: true,
        worked: None,
    })
}

/// Una respuesta distinta de las de la app.
struct Trial {
    name: String,
    query: Query,
    answers: Answers,
}

/// Las cuatro consultas, escondidas de una en una, y la de las imágenes contestada.
fn trials() -> Vec<Trial> {
    let hidden = QUERIES.map(|query| Trial {
        name: format!("sin {}", query.name()),
        query,
        answers: Answers {
            hidden: query.hidden(),
            images: false,
        },
    });
    let query = Query::KittyImages;
    let images = Trial {
        name: format!("diciendo que hay {}", query.name()),
        query,
        answers: Answers {
            images: true,
            ..Answers::default()
        },
    };
    hidden.into_iter().chain([images]).collect()
}

fn shown(visited: &Visited) -> Shown<'_> {
    Shown {
        screen: &visited.screen,
        state: visited.state,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    #[test]
    fn de_un_panico_se_dice_el_sitio_y_no_el_mensaje() {
        static SAID: Mutex<Vec<String>> = Mutex::new(Vec::new());
        panic::set_hook(Box::new(|info| {
            SAID.lock().unwrap().push(crash_notice(info));
        }));
        let ours = panic::catch_unwind(|| panic!("SECRETO"));
        // En otro crate, y el sitio es un archivo de la carpeta del usuario.
        let theirs = panic::catch_unwind(|| {
            let mut number = serde_json::Value::from(1);
            number["SECRETO"] = 2.into();
        });
        let _ = panic::take_hook();
        assert!(ours.is_err() && theirs.is_err());
        let said = SAID.lock().unwrap();
        let home = env::home_dir().unwrap();
        for (said, file) in said.iter().zip(["main.rs:", "index.rs:"]) {
            let place = "agent-smoke: ha fallado el propio programa, en ";
            assert!(said.starts_with(place) && said.contains(file), "{said}");
            assert!(!said.contains("SECRETO"), "{said}");
            assert!(!said.contains(home.to_str().unwrap()), "{said}");
        }
        assert_eq!(said.len(), 2);
    }
}
