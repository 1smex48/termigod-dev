//! La app en otro proceso, para matarla sin que se entere.
//!
//! Es este mismo binario, al que se le pide que ejecute solo una prueba: ella ve que le toca
//! hacer de app ([`App::config`]) y, en vez de probar nada, lleva unas sesiones hasta donde
//! quiera y se queda esperando ([`App::wait_to_be_killed`]).

use std::io::{BufRead, BufReader, PipeWriter, pipe};
use std::path::Path;

use tg_core::CoreConfig;
use tg_pty::{CommandSpec, Program, ProgramSpec, Stream};

use crate::studio::Studio;
use crate::support::{assert_alive, config_in, is_alive, kill, try_kill, wait_gone};

/// La variable de entorno con la carpeta de todo. Solo la tiene el proceso que hace de app.
const HOME_VAR: &str = "TG_CORE_TEST_HOME";

/// La del `PATH` que tiene que ver su núcleo. El del proceso es el de cargo: con él encuentra
/// Windows la DLL de libghostty-vt, que en la app de verdad está a su lado.
const PATH_VAR: &str = "TG_CORE_TEST_PATH";

/// Lo que dice cuando ya se la puede matar, con su número de proceso detrás.
const READY: &str = "lista para que la maten: ";

pub struct App {
    pid: u32,
    /// Al soltarlo muere la app, si sigue viva, con lo que haya lanzado. En Linux y macOS, lo
    /// que sobrevive a una muerta no lo mata esto: ver [`Survivor`].
    _program: Program,
    /// Su entrada. Si este proceso muere antes, se le acaba, y ella acaba.
    _input: PipeWriter,
}

impl App {
    /// La lanza, y espera a que las sesiones estén como quiere `test`. Empieza en el
    /// repositorio.
    #[track_caller]
    pub fn start(studio: &Studio, test: &str) -> Self {
        let mut env = studio.config().env;
        let path = env.iter().rfind(|(name, _)| name == "PATH");
        let path = path.unwrap().1.clone();
        env.extend([
            ("PATH".into(), std::env::var_os("PATH").unwrap()),
            (PATH_VAR.into(), path),
            (HOME_VAR.into(), studio.home().into()),
        ]);
        let (from_us, input) = pipe().unwrap();
        let (output, to_us) = pipe().unwrap();
        let args = [test, "--exact", "--nocapture", "--test-threads=1"];
        let program = Program::spawn(ProgramSpec {
            command: CommandSpec::Args {
                program: std::env::current_exe().unwrap(),
                args: args.map(Into::into).into(),
            },
            cwd: studio.path("repo"),
            env,
            stdin: Some(from_us.into()),
            stdout: Some(to_us.into()),
            stderr: Some(our_errors()),
        });
        let program = program.unwrap();
        let mut said = Vec::new();
        for line in BufReader::new(output).lines().map_while(Result::ok) {
            if let Some(pid) = line.strip_prefix(READY) {
                return Self {
                    pid: pid.parse().unwrap(),
                    _program: program,
                    _input: input,
                };
            }
            said.push(line);
        }
        panic!("la app ha acabado antes de tiempo: {said:#?}");
    }

    /// Si a este proceso le toca hacer de app, con qué configuración. El entorno es el suyo,
    /// como en la de verdad, menos el `PATH`.
    pub fn config() -> Option<CoreConfig> {
        let home = std::env::var_os(HOME_VAR)?;
        let path = std::env::var_os(PATH_VAR)?;
        let env = std::env::vars_os().chain([("PATH".into(), path)]);
        Some(CoreConfig {
            env: env.collect(),
            ..config_in(Path::new(&home))
        })
    }

    /// Dice que está lista, y espera. Si muere quien la lanzó, sigue y acaba.
    pub fn wait_to_be_killed() {
        println!("\n{READY}{}", std::process::id());
        let _ = std::io::stdin().read_line(&mut String::new());
    }

    /// La mata sin avisarla: no se entera, ni puede cerrar nada.
    #[track_caller]
    pub fn kill(&self) {
        kill(self.pid);
        wait_gone(self.pid);
    }
}

/// Donde escribe sus errores la prueba: ahí salen también los de la app.
fn our_errors() -> Stream {
    #[cfg(unix)]
    use std::os::fd::AsFd as _;
    #[cfg(windows)]
    use std::os::windows::io::AsHandle as _;
    let errors = std::io::stderr();
    #[cfg(unix)]
    let errors = errors.as_fd().try_clone_to_owned();
    #[cfg(windows)]
    let errors = errors.as_handle().try_clone_to_owned();
    errors.unwrap()
}

/// Un programa que sobrevive a la app. Muere al soltar esto, también si la prueba falla antes de
/// llegar a mirarlo: solo, tardaría los dos minutos que vive un `fake-agent`.
pub struct Survivor(pub u32);

impl Survivor {
    #[track_caller]
    pub fn assert_alive(&self) {
        assert_alive(self.0);
    }
}

impl Drop for Survivor {
    fn drop(&mut self) {
        // Si ya no está, su número puede ser de otro.
        if is_alive(self.0) {
            try_kill(self.0);
        }
    }
}
