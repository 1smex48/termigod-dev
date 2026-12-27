//! Lanzar `agent-smoke` con un `claude` de mentira, y mirar lo que dicen los dos.

use std::collections::VecDeque;
use std::env;
use std::fmt::Write;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use tg_testkit::fake_agent::{
    CtrlC, LIFETIME_VAR, Order, REPORTS_VAR, Report, Role, SCRIPT_VAR, Script, ScriptFile,
    VERSION_VAR, install, reports,
};

/// La palabra que va en todo lo que pinta el agente de mentira, y en las variables que
/// podrían llevar algo del usuario. `agent-smoke` no la dice nunca.
pub use tg_testkit::fake_agent::battery::SECRET;

/// Lo que se espera a algo que tiene que pasar. Es largo para una máquina cargada.
pub const LIMIT: Duration = Duration::from_secs(60);

/// La carpeta en la que se le lanza, dentro de la del test.
const WORK: &str = "trabajo";

/// La versión que dice de serie.
pub fn version(role: Role) -> &'static str {
    let is_number = |word: &&str| word.starts_with(|c: char| c.is_ascii_digit());
    let mut words = role.answer().split([' ', 'v']);
    words.find(is_number).unwrap()
}

/// Una carpeta con los guiones y un agente, que es `fake-agent`.
pub struct Stage {
    role: Role,
    /// El guion que lee el próximo arranque.
    file: ScriptFile,
    /// Los de los siguientes. Cada uno se pone en su sitio cuando el agente de antes ya
    /// ha leído el suyo. Los que vengan detrás del último repiten el último.
    next: Mutex<VecDeque<Script>>,
    launched: AtomicUsize,
}

/// Cómo ha acabado `agent-smoke`.
#[derive(Debug)]
pub struct Ran {
    pub code: Option<i32>,
    pub out: String,
    pub err: String,
}

impl Stage {
    pub fn new(script: impl Into<Script>) -> Self {
        Self::of(Role::ClaudeCode, [script.into()])
    }

    /// Con un guion para cada arranque.
    pub fn of(role: Role, scripts: impl IntoIterator<Item = Script>) -> Self {
        let mut scripts = scripts.into_iter();
        let file = scripts.next().unwrap().save_temp().unwrap();
        install(&file.dir().join(role.file())).unwrap();
        fs::create_dir(file.dir().join(WORK)).unwrap();
        Self {
            role,
            file,
            next: Mutex::new(scripts.collect()),
            launched: AtomicUsize::new(0),
        }
    }

    /// Una carpeta vacía en la que lanzarlo. Está en la del test, que se borra al acabar.
    pub fn work(&self) -> PathBuf {
        self.dir().join(WORK)
    }

    /// Los argumentos para lanzar a su agente en [`work`](Self::work), y esos otros.
    pub fn args(&self, more: &[&str]) -> Vec<String> {
        let work = self.work();
        let ours = [
            "--agent",
            self.role.id(),
            "--folder",
            work.to_str().unwrap(),
        ];
        ours.iter().chain(more).map(ToString::to_string).collect()
    }

    /// Lo ejecuta con [`args`](Self::args).
    pub fn run_here(&self, more: &[&str]) -> Ran {
        let args = self.args(more);
        self.run(&args.iter().map(String::as_str).collect::<Vec<_>>())
    }

    pub fn dir(&self) -> &Path {
        self.file.dir()
    }

    fn copy(&self) -> PathBuf {
        self.dir().join("avisos.txt")
    }

    /// Lo que cambia en el entorno. El `PATH` se queda con la carpeta del test: así no
    /// se puede encontrar el agente de verdad.
    pub fn env(&self) -> [(&'static str, String); 7] {
        let text = |path: &Path| path.to_str().unwrap().to_owned();
        [
            ("PATH", text(self.dir())),
            (SCRIPT_VAR, text(&self.file.path())),
            (REPORTS_VAR, text(&self.copy())),
            (VERSION_VAR, self.role.answer().to_owned()),
            // Si algo falla, no se queda ninguno dando vueltas.
            (LIFETIME_VAR, "90000".to_owned()),
            // Como si lo lanzara otro agente.
            ("CLAUDECODE", "1".to_owned()),
            ("CLAUDE_CODE_USER_EMAIL", SECRET.to_owned()),
        ]
    }

    pub fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_agent-smoke"));
        command
            .args(args)
            .envs(self.env())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        command
    }

    /// Lo ejecuta hasta que acaba. En todos los finales comprueba que no dice nada de
    /// la pantalla y que no ha quedado ningún proceso.
    pub fn run(&self, args: &[&str]) -> Ran {
        let smoke = self.command(args).spawn().unwrap();
        let smoke = thread::spawn(move || smoke.wait_with_output().unwrap());
        while !smoke.is_finished() {
            self.advance();
            thread::sleep(Duration::from_millis(5));
        }
        let output = smoke.join().unwrap();
        let ran = Ran {
            code: output.status.code(),
            out: String::from_utf8(output.stdout).unwrap(),
            err: String::from_utf8(output.stderr).unwrap(),
        };
        assert_says_nothing(&ran.out);
        assert_says_nothing(&ran.err);
        for pid in self.pids() {
            wait_gone(pid);
        }
        ran
    }

    /// Pone el guion siguiente si el último agente ya tiene el suyo.
    pub fn advance(&self) {
        let is_pid = |report: &Report| matches!(report, Report::Pid(_));
        let launched = self
            .reports()
            .iter()
            .filter(|report| is_pid(report))
            .count();
        if launched > self.launched.load(Ordering::SeqCst) {
            self.launched.store(launched, Ordering::SeqCst);
            if let Some(script) = self.next.lock().unwrap().pop_front() {
                let new = self.dir().join("nuevo.txt");
                fs::write(&new, script.to_string()).unwrap();
                fs::rename(new, self.file.path()).unwrap();
            }
        }
    }

    /// Lo que ha dicho en cada arranque, contando desde que dice su identificador.
    pub fn launches(&self) -> Vec<Vec<Report>> {
        let mut launches: Vec<Vec<Report>> = Vec::new();
        for report in self.reports() {
            match report {
                Report::Pid(_) => launches.push(Vec::new()),
                report => launches.last_mut().unwrap().push(report),
            }
        }
        launches
    }

    /// Lo que ha dicho el agente hasta ahora. Se lee línea a línea: dos arranques que dicen
    /// lo mismo no son uno repetido.
    pub fn reports(&self) -> Vec<Report> {
        let copy = fs::read(self.copy()).unwrap_or_default();
        copy.split(|&byte| byte == b'\n')
            .flat_map(reports)
            .collect()
    }

    /// Los identificadores que ha dicho, el suyo y los de sus hijos.
    pub fn pids(&self) -> Vec<u32> {
        let pid = |report| match report {
            Report::Pid(pid) | Report::Child(pid) => Some(pid),
            _ => None,
        };
        self.reports().into_iter().filter_map(pid).collect()
    }

    /// Todo lo que le ha llegado por la entrada.
    pub fn received(&self) -> Vec<u8> {
        received(&self.reports())
    }

    /// Espera a que haya dicho dos identificadores, y los da.
    pub fn wait_two_pids(&self) -> Vec<u32> {
        let start = Instant::now();
        loop {
            let pids = self.pids();
            if pids.len() == 2 {
                return pids;
            }
            assert!(start.elapsed() < LIMIT, "{:?}", self.reports());
            thread::sleep(Duration::from_millis(5));
        }
    }
}

/// Los bytes de esos avisos.
pub fn received(reports: &[Report]) -> Vec<u8> {
    let bytes = |report: &Report| match report {
        Report::Received(bytes) => bytes.clone(),
        _ => Vec::new(),
    };
    reports.iter().flat_map(bytes).collect()
}

#[track_caller]
pub fn assert_says_nothing(text: &str) {
    assert!(!text.contains(SECRET), "{text}");
    let home = env::home_dir().unwrap();
    assert!(!text.contains(home.to_str().unwrap()), "{text}");
}

/// Si hay un agente vivo con ese identificador.
pub fn is_alive(pid: u32) -> bool {
    if cfg!(windows) {
        let output = Command::new("tasklist")
            .args(["/NH", "/FO", "CSV", "/FI", &format!("PID eq {pid}")])
            .output()
            .unwrap();
        let shown = String::from_utf8_lossy(&output.stdout);
        Role::ALL.iter().any(|role| shown.contains(&role.file()))
    } else {
        let status = Command::new("kill")
            .args(["-0", &pid.to_string()])
            .stderr(Stdio::null())
            .status()
            .unwrap();
        status.success()
    }
}

/// Espera un momento a que no quede ese proceso: en Unix, uno que ya ha muerto está en
/// la lista hasta que lo recogen. Vive mucho más que eso si nadie lo mata.
#[track_caller]
pub fn wait_gone(pid: u32) {
    let start = Instant::now();
    while is_alive(pid) {
        let waited = start.elapsed();
        assert!(waited < Duration::from_secs(10), "el {pid} sigue vivo");
        thread::sleep(Duration::from_millis(20));
    }
}

/// Lo que hace el agente antes de pintar: decir quién es y lanzar un hijo, que se
/// queda vivo si nadie lo mata.
pub fn start() -> Vec<Order> {
    vec![
        Order::Pid,
        Order::Child { detached: false },
        survive_late_ctrl_c(),
        Order::Raw,
        Order::Title(SECRET.into()),
        // Un aviso y un estado, que también llevan texto.
        Order::Write(format!("\x1b]9;{SECRET}\x07").into()),
        Order::Osc7501(format!("state=idle:app={SECRET}:msg=U0VDUkVUTw==").into()),
    ]
}

/// Para que no lo mate un Ctrl+C que le llegue cuando ya está saliendo y ha dejado el
/// terminal como estaba. Le pasa con la máquina cargada: ha hecho caso del primero, y el
/// segundo llega antes de que acabe. En modo crudo no cambia nada.
pub fn survive_late_ctrl_c() -> Order {
    Order::OnCtrlC(CtrlC::Ignore)
}

/// Borra la pantalla y pinta cada texto en su fila, contando desde 1.
pub fn paint(rows: &[(u16, &str)]) -> Order {
    Order::Write(format!("\x1b[2J{}", placed(rows)).into())
}

/// Lo que pinta cada texto en su fila, sin borrar nada.
fn placed(rows: &[(u16, &str)]) -> String {
    let mut bytes = String::new();
    for (row, text) in rows {
        write!(bytes, "\x1b[{row};1H{text}").unwrap();
    }
    bytes
}

/// Una pantalla con la forma de la principal de Claude Code.
pub fn main_screen() -> Order {
    Order::Write(format!("\x1b[2J{}", main_rows()).into())
}

/// Lo que la pinta sobre lo que haya, que llega como mucho a la fila 8.
pub fn main_rows() -> String {
    let rule = "─".repeat(120);
    placed(&[
        (1, "       Claude Code v0 SECRETO"),
        (2, "       SECRETO@ejemplo.test"),
        (5, &rule),
        (6, "> Try \"SECRETO\""),
        (7, &rule),
        (8, "  ? for shortcuts"),
    ])
}

/// Una pantalla con la forma del diálogo de confianza.
pub fn trust_dialog() -> Order {
    paint(&[
        (2, "Accessing workspace: SECRETO"),
        (4, "Is this a project you trust?"),
        (6, "❯ 1. Yes, I trust this folder"),
        (7, "  2. No, exit"),
        (9, "Enter to confirm · Esc to cancel"),
    ])
}

/// Lo ejecuta hasta que `done` dice que vale, diez veces como mucho, y da la última.
///
/// Es para lo que el agente tiene que hacer dentro de un plazo de `agent-smoke`: taparse
/// con un diálogo antes de un segundo, contestar en los 400 ms de entre los dos Ctrl+C o
/// salir en 3 s. Con la máquina cargada puede no caber (se ha visto con 48 bucles
/// ocupando 24 hilos), y entonces `agent-smoke` hace otra cosa, y hace bien.
pub fn run_in_time(orders: &[Order], done: impl Fn(&Stage, &Ran) -> bool) -> (Stage, Ran) {
    let mut left = 10;
    loop {
        let stage = Stage::new(script(orders.iter().cloned()));
        let ran = stage.run(&[]);
        left -= 1;
        if left == 0 || done(&stage, &ran) {
            return (stage, ran);
        }
    }
}

/// El guion entero: `start` y después esas órdenes.
pub fn script(orders: impl IntoIterator<Item = Order>) -> Vec<Order> {
    let mut script = start();
    script.extend(orders);
    script
}

/// Espera un Ctrl+C, y dice todo lo que le llegue.
pub fn read_ctrl_c() -> Order {
    Order::Read(Some(b"\x03".into()))
}
