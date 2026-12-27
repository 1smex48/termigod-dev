//! La máquina de verdad, con `fake-agent` en el lugar de un agente.
//!
//! Se le pone el nombre del agente, y en su misma carpeta un guion que se llama
//! `--version`: es lo que lee al preguntarle la versión, que se hace desde ahí.

use std::io::Write;
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};

use tg_agent::{AgentAdapter, AgentVersion, VersionCheck};
use tg_testkit::fake_agent::{self, Order, REPORTS_VAR, Report, Script, reports};

use super::*;

/// De sobra para que pase algo, también en una máquina cargada.
const LIMIT: Duration = Duration::from_secs(60);

/// Una carpeta temporal que se borra al soltarla, con espacios y tildes en el nombre.
struct Sandbox(PathBuf);

impl Sandbox {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        // Sin enlaces ni nombres cortos por el camino: un proceso dice su carpeta así.
        let temp = plain(fs::canonicalize(std::env::temp_dir()).unwrap());
        let process = std::process::id();
        let folder = loop {
            let number = NEXT.fetch_add(1, Ordering::Relaxed);
            let folder = temp.join(format!("tg-agente ñ-{process}-{number}"));
            match fs::create_dir(&folder) {
                Ok(()) => break folder,
                // La dejó otro proceso con el mismo identificador.
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => panic!("{error}"),
            }
        };
        Self(folder)
    }

    /// Una carpeta nueva.
    fn folder(&self, name: &str) -> PathBuf {
        let folder = self.0.join(name);
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    /// Donde un agente deja sus avisos.
    fn reports_file(&self) -> PathBuf {
        self.0.join("avisos")
    }

    /// Los procesos que ha dicho que hay: él y sus hijos.
    fn processes(&self) -> Vec<u32> {
        let text = fs::read(self.reports_file()).unwrap_or_default();
        let pids = reports(&text)
            .into_iter()
            .filter_map(|report| match report {
                Report::Pid(pid) | Report::Child(pid) => Some(pid),
                _ => None,
            });
        pids.collect()
    }

    /// Una máquina con esas carpetas en su `PATH`, y algo más en el entorno.
    fn machine(&self, path: &[&Path], more: &[(&str, &str)]) -> LocalMachine {
        LocalMachine::new(self.env(path, more))
    }

    fn env(&self, path: &[&Path], more: &[(&str, &str)]) -> EnvVars {
        let kept = std::env::vars_os().filter(|(name, _)| {
            let name = name.to_string_lossy().to_uppercase();
            name != "PATH" && !name.starts_with("TG_")
        });
        let path = std::env::join_paths(path).unwrap();
        let ours = [
            ("PATH".into(), path),
            (REPORTS_VAR.into(), self.reports_file().into()),
        ];
        let more = more
            .iter()
            .map(|&(name, value)| (name.into(), value.into()));
        EnvVars::new(kept.chain(ours).chain(more).collect())
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        // Un programa recién muerto puede tener todavía aquí su carpeta actual.
        for _ in 0..50 {
            if fs::remove_dir_all(&self.0).is_ok() {
                return;
            }
            thread::sleep(Duration::from_millis(20));
        }
    }
}

/// La ruta sin el prefijo que le pone Windows al quitarle los enlaces.
fn plain(path: PathBuf) -> PathBuf {
    match path.to_str().and_then(|path| path.strip_prefix(r"\\?\")) {
        Some(short) => short.into(),
        None => path,
    }
}

/// El nombre de un ejecutable en este sistema.
fn exe(name: &str) -> String {
    format!("{name}{}", std::env::consts::EXE_SUFFIX)
}

/// Pone en `folder` un agente que hace eso cuando se le pregunta la versión.
fn install(folder: &Path, name: &str, orders: impl Into<Vec<Order>>) -> PathBuf {
    let program = folder.join(exe(name));
    let fake = fake_agent::path().unwrap();
    #[cfg(windows)]
    fs::copy(fake, &program).unwrap();
    // Un enlace, porque Linux no ejecuta un archivo que alguien acaba de escribir si otro
    // hilo lanza un programa a la vez.
    #[cfg(unix)]
    std::os::unix::fs::symlink(fake, &program).unwrap();
    fs::write(folder.join("--version"), Script::from(orders).to_string()).unwrap();
    program
}

fn said(text: &str) -> Order {
    Order::Write(text.into())
}

/// Una carpeta que lleva a otra. En Windows es una unión, que no pide permisos.
fn link_folder(link: &Path, to: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(to, link).unwrap();
    #[cfg(windows)]
    {
        let mut command = Command::new("cmd");
        command.args(["/C", "mklink", "/J"]).arg(link).arg(to);
        assert!(command.output().unwrap().status.success(), "mklink /J");
    }
}

/// Si un proceso sigue vivo.
fn is_alive(pid: u32) -> bool {
    let pid = pid.to_string();
    let output = if cfg!(windows) {
        Command::new("tasklist")
            .args(["/NH", "/FO", "CSV", "/FI", &format!("PID eq {pid}")])
            .output()
    } else {
        Command::new("ps")
            .args(["-o", "stat=", "-p", &pid])
            .output()
    };
    let text = String::from_utf8_lossy(&output.unwrap().stdout).into_owned();
    if cfg!(windows) {
        text.contains(&format!("\"{pid}\""))
    } else {
        // Uno que ha acabado y que nadie ha recogido todavía sale con una `Z`.
        !text.trim().is_empty() && !text.trim().starts_with('Z')
    }
}

fn wait_gone(processes: &[u32]) {
    let start = Instant::now();
    while let Some(pid) = processes.iter().find(|&&pid| is_alive(pid)) {
        assert!(start.elapsed() < LIMIT, "el proceso {pid} sigue vivo");
        thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn se_busca_en_las_carpetas_del_path_en_su_orden() {
    let sandbox = Sandbox::new();
    let folders = ["vacía", "uno", "dos"].map(|name| sandbox.folder(name));
    let name = exe("codex");
    // Un alias de la tienda de Windows es un archivo vacío, y una carpeta no es un programa.
    let alias = sandbox.folder("alias");
    fs::write(alias.join(&name), "").unwrap();
    let named = sandbox.folder("carpeta");
    fs::create_dir(named.join(&name)).unwrap();
    let first = install(&folders[1], "codex", []);
    let second = install(&folders[2], "codex", []);
    let [empty, one, two] = folders.each_ref().map(PathBuf::as_path);
    let machine = sandbox.machine(&[empty, &alias, &named, one, two], &[]);
    let name = Path::new(&name);
    assert_eq!(machine.find(name), Some(first));
    assert_eq!(machine.find(Path::new("claude")), None);
    let machine = sandbox.machine(&[two, one], &[]);
    assert_eq!(machine.find(name), Some(second));
    // Sin `PATH` no hay dónde mirar, y las que no son una ruta completa no cuentan.
    let machine = sandbox.machine(&[Path::new("."), Path::new("")], &[]);
    assert_eq!(machine.find(Path::new("Cargo.toml")), None);
    assert_eq!(LocalMachine::new(EnvVars::default()).find(name), None);
}

/// Un nombre con carpetas delante no se busca en el `PATH`: sería otra forma de salirse de
/// él.
#[test]
fn una_ruta_se_mira_solo_si_es_completa() {
    let sandbox = Sandbox::new();
    let folder = sandbox.folder("a/b");
    let program = install(&folder, "codex", []);
    let above = sandbox.0.join("a");
    let machine = sandbox.machine(&[&above, &folder], &[]);
    assert_eq!(machine.find(&program), Some(program.clone()));
    let name = exe("codex");
    for relative in [
        Path::new("b").join(&name),
        Path::new("..").join("a").join("b").join(&name),
        Path::new(".").join(&name),
        PathBuf::from(".."),
        PathBuf::new(),
    ] {
        assert_eq!(machine.find(&relative), None, "{}", relative.display());
    }
    assert_eq!(machine.find(&folder), None);
    assert_eq!(machine.find(&folder.join("falta")), None);
    // El que da el usuario vale tal como está, también si es un alias de la tienda.
    let alias = folder.join(exe("alias"));
    fs::write(&alias, "").unwrap();
    assert_eq!(machine.find(&alias), Some(alias));
}

#[test]
fn lo_que_este_dentro_del_repositorio_no_se_usa() {
    let sandbox = Sandbox::new();
    let (repo, users) = (sandbox.folder("repo"), sandbox.folder("casa/bin"));
    // Lo que añade `npm run` al `PATH`, y un enlace que lleva ahí.
    let bin = sandbox.folder("repo/node_modules/.bin");
    let link = sandbox.0.join("enlace");
    link_folder(&link, &bin);
    let theirs = install(&bin, "codex", [said("codex-cli 9.9.9\n"), Order::Args]);
    let ours = install(&users, "codex", [Order::Env("PATH".into())]);
    let name = exe("codex");
    let name = Path::new(&name);
    let path = [link.as_path(), &bin, &users];
    let machine = || sandbox.machine(&path, &[]);

    assert_eq!(machine().find(name), Some(link.join(name)));
    let outside = machine().outside(std::slice::from_ref(&repo));
    assert_eq!(outside.find(name), Some(ours.clone()));
    // Tampoco lo encuentra el agente, si busca con qué ejecutarse.
    let answer = outside.ask_version(&ours).unwrap();
    let value = users.to_str().unwrap().as_bytes().to_vec();
    let expected = Report::Env {
        name: "PATH".into(),
        value: Some(value),
    };
    assert_eq!(reports(answer.as_bytes()), [expected]);
    // El que ha elegido el usuario, con su ruta, sí.
    assert_eq!(outside.find(&theirs), Some(theirs));

    // Preguntando por un enlace al repositorio es lo mismo, y otro que empiece igual es
    // otro.
    let link = sandbox.0.join("otro enlace");
    link_folder(&link, &repo);
    let outside = machine().outside(&[sandbox.0.join("falta"), link]);
    assert_eq!(outside.find(name), Some(ours.clone()));
    if cfg!(windows) {
        let upper = repo.to_str().unwrap().to_uppercase().into();
        assert_eq!(machine().outside(&[upper]).find(name), Some(ours));
    }
    let outside = machine().outside(&[sandbox.folder("rep")]);
    assert_eq!(outside.find(name), Some(path[0].join(name)));
}

/// Un enlace que está en el repositorio y lleva fuera, al que se llega por otro: ni la carpeta
/// escrita ni la del final están dentro, y quien elige el programa es el repositorio.
#[test]
fn por_un_enlace_del_repositorio_que_lleva_fuera_tampoco() {
    let sandbox = Sandbox::new();
    let (repo, other) = (sandbox.folder("repo"), sandbox.folder("de otro"));
    install(&other, "codex", []);
    link_folder(&repo.join("bin"), &other);
    let link = sandbox.0.join("enlace");
    link_folder(&link, &repo);
    let name = exe("codex");
    let folder = link.join("bin");
    let machine = || sandbox.machine(&[&folder], &[]);
    assert_eq!(machine().outside(&[repo]).find(Path::new(&name)), None);
    // Para otro repositorio es una carpeta cualquiera.
    let elsewhere = machine().outside(&[sandbox.folder("otro")]);
    assert_eq!(elsewhere.find(Path::new(&name)), Some(folder.join(&name)));
}

/// Hay quien tiene su carpeta de usuario entera en git, y los agentes se instalan ahí.
#[test]
fn un_repositorio_que_es_la_carpeta_del_usuario_no_cuenta() {
    let sandbox = Sandbox::new();
    let home = sandbox.folder("casa");
    let bin = sandbox.folder("casa/.local/bin");
    let program = install(&bin, "claude", []);
    let name = exe("claude");
    let variable = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    let home_text = home.to_str().unwrap();
    let machine = || sandbox.machine(&[&bin], &[(variable, home_text)]);
    for repository in [&home, &sandbox.0] {
        let machine = machine().outside(std::slice::from_ref(repository));
        assert_eq!(machine.find(Path::new(&name)), Some(program.clone()));
    }
    let machine = machine().outside(&[sandbox.folder("casa/.local")]);
    assert_eq!(machine.find(Path::new(&name)), None);
}

/// Hay discos en los que no se pueden seguir los enlaces: se compara como está escrito.
#[test]
fn dentro_es_dentro_aunque_no_se_pueda_mirar() {
    let folder = Path::new("no está/repo");
    assert!(is_inside(&folder.join("bin"), folder));
    assert!(!is_inside(Path::new("no está/repo-2/bin"), folder));
    // Sin carpeta de usuario, no está en ninguna.
    assert!(!is_inside(Path::new(""), folder));
}

/// Las carpetas del `PATH` llevan el nombre de la cuenta del usuario.
#[test]
fn su_debug_no_ensena_el_valor_de_ninguna_variable() {
    let sandbox = Sandbox::new();
    let machine = sandbox.machine(&[&sandbox.0], &[("CLAVE", "secreto")]);
    let debug = format!("{machine:?}");
    assert!(debug.contains("\"CLAVE\""), "{debug}");
    for value in ["secreto", "tg-agente"] {
        assert!(!debug.contains(value), "{debug}");
    }
}

/// Se le pregunta desde su carpeta: en la actual, que puede ser la de un repositorio, hay
/// programas que leen de ahí su configuración antes de contestar.
#[test]
fn se_le_pregunta_solo_eso_y_desde_su_carpeta() {
    let sandbox = Sandbox::new();
    let folder = sandbox.folder("bin");
    let asked = [
        "NO_COLOR",
        "DISABLE_AUTOUPDATER",
        "OPENCODE_DISABLE_AUTOUPDATE",
    ];
    // Una la pone cargo a cada test, y otra está en el entorno que se da.
    let others = ["CARGO_MANIFEST_DIR", "MIA"];
    let mut orders = vec![Order::Args, Order::Cwd];
    orders.extend(
        asked
            .iter()
            .chain(&others)
            .map(|&name| Order::Env(name.into())),
    );
    let program = install(&folder, "claude", orders);
    let env = sandbox.env(&[&folder], &[("MIA", "sí"), ("DISABLE_AUTOUPDATER", "0")]);
    let mut env = env.into_vec();
    env.retain(|(name, _)| name != others[0]);
    let answer = LocalMachine::new(EnvVars::new(env)).ask_version(&program);
    let mut expected = vec![
        Report::Args("--version".into()),
        Report::Cwd(folder.to_str().unwrap().into()),
    ];
    let values = asked
        .map(|_| Some("1"))
        .into_iter()
        .chain([None, Some("sí")]);
    for (name, value) in asked.iter().chain(&others).zip(values) {
        expected.push(Report::Env {
            name: (*name).into(),
            value: value.map(Into::into),
        });
    }
    assert_eq!(reports(answer.unwrap().as_bytes()), expected);
}

/// Con la entrada de la app, uno que la lea esperaría a que alguien escriba; y lo que diga
/// en sus errores no se enseña.
///
/// Pregunta otro proceso, que es este mismo test con las dos cosas puestas: nextest deja la
/// entrada vacía, y así no se notaría.
#[test]
fn ni_le_llega_la_entrada_de_la_app_ni_escribe_en_sus_errores() {
    const CHILD: &str = "TG_AGENT_PTY_ASKS";
    if std::env::var_os(CHILD).is_some() {
        let sandbox = Sandbox::new();
        let machine = sandbox.machine(&[], &[]);
        let version = "codex-cli 1.2.3\n";
        let folder = sandbox.folder("lee");
        let program = install(&folder, "codex", [Order::Read(None), said(version)]);
        let answer = machine.ask_version(&program).unwrap();
        assert!(answer.ends_with(version), "{answer}");
        // Un guion que no se entiende: lo dice en sus errores, y acaba mal.
        let folder = sandbox.folder("se queja");
        let program = install(&folder, "codex", []);
        fs::write(folder.join("--version"), "esto no es una orden").unwrap();
        let mut command = Command::new(&program);
        let output = command.arg("--version").current_dir(&folder).output();
        assert!(!output.unwrap().stderr.is_empty());
        assert_eq!(machine.ask_version(&program), None);
        return;
    }
    let name = "machine::tests::ni_le_llega_la_entrada_de_la_app_ni_escribe_en_sus_errores";
    // Esta no se cierra mientras dura el test.
    let (input, _open) = io::pipe().unwrap();
    let output = Command::new(std::env::current_exe().unwrap())
        .args([name, "--exact", "--nocapture"])
        .env(CHILD, "1")
        .stdin(input)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stdout}\n{stderr}");
    assert!(stdout.contains("1 passed"), "{stdout}");
    assert_eq!(stderr, "");
}

/// Con un hijo que tiene abierta su salida, como el lanzador de npm con el agente de
/// verdad.
#[test]
fn uno_que_no_contesta_se_mata_con_lo_que_haya_lanzado() {
    // El plazo tiene que dar para que arranquen los dos, y en una máquina cargada puede
    // hacer falta otro más largo.
    for seconds in [2, 10, 40] {
        let sandbox = Sandbox::new();
        let folder = sandbox.folder("bin");
        let orders = [
            said("codex-cli 1.2.3\n"),
            Order::Pid,
            Order::Child { detached: false },
            Order::Hang,
        ];
        let program = install(&folder, "codex", orders);
        let mut machine = sandbox.machine(&[&folder], &[]);
        machine.answer_time = Duration::from_secs(seconds);
        assert_eq!(machine.ask_version(&program), None);
        let processes = sandbox.processes();
        wait_gone(&processes);
        if processes.len() == 2 {
            return;
        }
    }
    panic!("no les da tiempo a arrancar");
}

/// Que un hijo se quede con la salida abierta no hace esperar a nadie.
#[test]
fn uno_que_acaba_y_deja_un_hijo_contesta_igual() {
    let sandbox = Sandbox::new();
    let folder = sandbox.folder("bin");
    let orders = [
        said("codex-cli 1.2.3\n"),
        Order::Child { detached: false },
        Order::Exit(0),
    ];
    let program = install(&folder, "codex", orders);
    let answer = sandbox.machine(&[&folder], &[]).ask_version(&program);
    assert!(answer.unwrap().starts_with("codex-cli 1.2.3\n"));
    let processes = sandbox.processes();
    assert_eq!(processes.len(), 1, "{processes:?}");
    wait_gone(&processes);
}

#[test]
fn uno_que_no_para_de_escribir_se_mata() {
    let sandbox = Sandbox::new();
    let folder = sandbox.folder("bin");
    let orders = [Order::Pid, Order::Flood(1024), Order::Hang];
    let program = install(&folder, "codex", orders);
    let mut machine = sandbox.machine(&[&folder], &[]);
    // Si se le dejara acabar, esto no acabaría a tiempo.
    machine.answer_time = 2 * LIMIT;
    let start = Instant::now();
    assert_eq!(machine.ask_version(&program), None);
    assert!(start.elapsed() < LIMIT);
    let processes = sandbox.processes();
    assert_eq!(processes.len(), 1);
    wait_gone(&processes);
}

#[test]
fn lo_que_contesta_no_deja_ningun_archivo_ni_pisa_a_otro() {
    let sandbox = Sandbox::new();
    // Uno que ya estaba con el primer nombre que toca.
    let old = format!("termigod-agente-{}-0", std::process::id());
    let old = sandbox.0.join(old);
    fs::write(&old, "de otro").unwrap();
    let _files = unnamed_file(&sandbox.0, &AtomicU32::new(0)).unwrap();
    let left = fs::read_dir(&sandbox.0).unwrap();
    let left: Vec<_> = left.map(|entry| entry.unwrap().path()).collect();
    assert_eq!(fs::read(&old).unwrap(), b"de otro");
    assert_eq!(left, [old]);
}

/// En Linux y macOS puede quedar alguien escribiendo cuando se lee.
#[test]
fn leer_la_respuesta_no_le_mueve_el_sitio_a_quien_siga_escribiendo() {
    let (mut writer, mut reader) = unnamed_file(&std::env::temp_dir(), &NEXT).unwrap();
    writer.write_all(b"codex-cli 1.2.3\n").unwrap();
    let mut start = [0; 5];
    reader.read_exact(&mut start).unwrap();
    writer.write_all(b"tarde").unwrap();
    assert_eq!(&start, b"codex");
    assert_eq!(io::read_to_string(reader).unwrap(), "-cli 1.2.3\ntarde");
}

#[test]
fn lo_que_no_es_una_respuesta_no_se_da() {
    let sandbox = Sandbox::new();
    let ask = |name: &str, orders: Vec<Order>| {
        let folder = sandbox.folder(name);
        let program = install(&folder, "codex", orders);
        sandbox.machine(&[&folder], &[]).ask_version(&program)
    };
    let version = "codex-cli 1.2.3\n";
    let long = |bytes: usize| "x".repeat(bytes);
    let limit = usize::try_from(ANSWER_BYTES).unwrap();
    assert_eq!(ask("bien", vec![said(version)]).unwrap(), version);
    assert_eq!(ask("nada", vec![]).unwrap(), "");
    assert_eq!(ask("falla", vec![said(version), Order::Exit(1)]), None);
    assert_eq!(ask("no es texto", vec![Order::Write(vec![0xff])]), None);
    // El tope cuenta también si acaba antes de que nadie se dé cuenta.
    let fits = ask("cabe", vec![said(&long(limit))]);
    assert_eq!(fits.map(|text| text.len()), Some(limit));
    assert_eq!(ask("no cabe", vec![said(&long(limit + 1))]), None);
    // Y uno que no arranca: ni está, ni es un programa.
    let folder = sandbox.folder("roto");
    let broken = folder.join(exe("codex"));
    let machine = sandbox.machine(&[&folder], &[]);
    assert_eq!(machine.ask_version(&broken), None);
    fs::write(&broken, "esto no es un programa").unwrap();
    assert_eq!(machine.ask_version(&broken), None);
}

/// De punta a punta: los tres de serie, cada uno con su nombre y su forma de decir la
/// versión.
#[test]
fn se_encuentran_los_tres() {
    let sandbox = Sandbox::new();
    for (agent, (name, answer, version)) in crate::agents().unwrap().iter().zip([
        ("claude", "2.1.346 (Claude Code)\n", (2, 1, 346)),
        ("codex", "codex-cli 0.180.0\n", (0, 180, 0)),
        ("opencode", "opencode v2.6.7\n", (2, 6, 7)),
    ]) {
        let folder = sandbox.folder(name);
        let program = install(&folder, name, [said(answer)]);
        let found = agent.detect(&sandbox.machine(&[&folder], &[]), None);
        let (major, minor, patch) = version;
        let version = VersionCheck::Supported(AgentVersion::new(major, minor, patch));
        let found = found.unwrap();
        assert_eq!((found.program, found.version), (program, version));
    }
}
