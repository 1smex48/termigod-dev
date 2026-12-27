//! El proceso: qué dice de sí mismo, cómo acaba y a quién lanza.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use tg_testkit::fake_agent::{
    self, CtrlC, HELP, LIFETIME_VAR, Order, REPORTS_VAR, Report, SCRIPT_VAR, Script, VERSION_VAR,
};

use crate::support::{Agent, Finished, LIMIT, command, is_alive, run, wait_gone};

#[test]
fn el_binario_se_compila_en_su_carpeta() {
    let path = fake_agent::path().unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(3)
        .unwrap();
    assert!(path.is_file());
    assert!(
        path.starts_with(root.join("target").join("fake-agent")),
        "{path:?}"
    );
    assert_eq!(fake_agent::path().unwrap(), path);
}

#[test]
fn dice_su_identificador_su_carpeta_y_su_entorno() {
    let agent = Agent::start_with(
        [
            Order::Pid,
            Order::Cwd,
            Order::Env("TG_FAKE_VALOR".to_owned()),
            Order::Env("TG_FAKE_VACIA".to_owned()),
            Order::Env("TG_FAKE_NO_ESTA".to_owned()),
            Order::Size,
            Order::WatchSize(50),
        ],
        |file| {
            let mut command = command();
            command
                .arg(file.name())
                .env("TG_FAKE_VALOR", "a b<ñ>=\\\n")
                .env("TG_FAKE_VACIA", "")
                .env_remove("TG_FAKE_NO_ESTA");
            command
        },
    );
    let pid = agent.pid();
    let dir = agent.dir().canonicalize().unwrap();
    let reports = agent.wait_for("los siete avisos", |output| {
        let reports = fake_agent::reports(output);
        (reports.len() == 7).then_some(reports)
    });
    let Report::Cwd(cwd) = &reports[1] else {
        panic!("{reports:?}");
    };
    let cwd = PathBuf::from(str::from_utf8(cwd).unwrap());
    assert_eq!(cwd.canonicalize().unwrap(), dir);
    let env = |name: &str, value: Option<&str>| Report::Env {
        name: name.to_owned(),
        value: value.map(Into::into),
    };
    assert_eq!(reports[0], Report::Pid(pid));
    assert_eq!(
        reports[2..],
        [
            env("TG_FAKE_VALOR", Some("a b<ñ>=\\\n")),
            env("TG_FAKE_VACIA", Some("")),
            env("TG_FAKE_NO_ESTA", None),
            // Por una tubería no hay tamaño.
            Report::Size(None),
            Report::Size(None),
        ]
    );
    let finished = agent.finish();
    assert_eq!(finished.code, Some(0));
    // Cada aviso, con su número y en su línea.
    let start = format!("<<0:pid:{pid}>>\r\n<<1:cwd:");
    assert!(finished.output.starts_with(start.as_bytes()));
    assert!(finished.output.ends_with(b">>\r\n<<6:size:none>>\r\n"));
}

/// Lo crea donde está, y no pisa nada.
#[test]
fn crea_un_archivo_en_su_carpeta_si_no_hay_otro() {
    let create = |name: &str, bytes: &str| Order::CreateFile {
        name: name.to_owned(),
        bytes: bytes.into(),
    };
    let agent = Agent::start([
        create("vacío de prueba", ""),
        create("lleno", " a\n"),
        Order::Pid,
        create("lleno", "otra cosa"),
        Order::Write("no llega".into()),
    ]);
    let dir = agent.dir().to_owned();
    agent.wait_report("que los haya creado", |report| {
        matches!(report, Report::Pid(_)).then_some(())
    });
    let read = |name: &str| std::fs::read(dir.join(name)).unwrap();
    assert_eq!(read("vacío de prueba"), b"");
    assert_eq!(read("lleno"), b" a\n");
    let finished = agent.finish();
    assert_eq!(finished.code, Some(fake_agent::EXIT_FAILED.into()));
    assert!(
        finished.errors.contains("`create-file lleno otra cosa`"),
        "{finished:?}"
    );
    assert!(!finished.output.ends_with(b"no llega"), "{finished:?}");
}

/// Así se hace pasar por otro programa, que recibe los argumentos que quiera quien
/// lo lanza y cuya pantalla no enseña nadie.
#[test]
fn con_el_guion_en_el_entorno_los_argumentos_son_de_otro() {
    let start = |args: &'static [&str]| {
        let script = [
            Order::Args,
            Order::Child { detached: false },
            Order::Write("hola".into()),
            Order::Exit(3),
        ];
        Agent::start_with(script, |file| {
            let mut command = command();
            command
                .args(args)
                .env(SCRIPT_VAR, file.path())
                .env(REPORTS_VAR, file.dir().join("avisos.txt"));
            command
        })
    };
    let agent = start(&["--modo", "a b"]);
    let copy = agent.dir().join("avisos.txt");
    // El hijo se queda vivo: el guion del entorno no es para él.
    let child = agent.wait_report("el hijo", |report| match report {
        Report::Child(pid) => Some(*pid),
        _ => None,
    });
    assert!(is_alive(child));
    agent.wait_text("hola");
    // Lo mismo que por la salida, y nada más.
    let expected = [Report::Args("--modo a b".into()), Report::Child(child)];
    assert_eq!(fake_agent::reports(&agent.output()), expected);
    let copied = std::fs::read(copy).unwrap();
    assert_eq!(fake_agent::reports(&copied), expected);
    assert!(!copied.ends_with(b"hola"));
    assert_eq!(agent.finish().code, Some(3));

    // Quien busca un programa le pregunta la versión, y eso no es ejecutarlo.
    let finished = start(&["--version"]).finish();
    let version = concat!(env!("CARGO_PKG_VERSION"), " (fake-agent)\n");
    assert_eq!(finished.output, version.as_bytes());
    assert_eq!((finished.code, finished.errors.as_str()), (Some(0), ""));

    // Cada agente la dice a su manera.
    let agent = Agent::start_with([], |file| {
        let mut command = command();
        command.arg("--version");
        command.env(SCRIPT_VAR, file.path());
        command.env(VERSION_VAR, "otro v1.2.3");
        command
    });
    assert_eq!(agent.finish().output, b"otro v1.2.3\n");
}

/// Con una carpeta de guiones, cada arranque hace el suyo aunque el de antes acabe de golpe,
/// y los que vienen detrás del último lo repiten. Preguntar la versión no gasta ninguno.
#[test]
fn cada_arranque_hace_su_guion() {
    let file = Script::default().save_temp().unwrap();
    let folder = file.dir().join("guiones");
    std::fs::create_dir(&folder).unwrap();
    for (number, code) in [(0, 5), (1, 6), (2, 7)] {
        let script = Script::from([Order::Exit(code)]).to_string();
        std::fs::write(folder.join(format!("{number}.txt")), script).unwrap();
    }
    let run = |arg: &str| {
        let mut command = command();
        command.arg(arg).env(SCRIPT_VAR, &folder);
        command.output().unwrap().status.code()
    };
    let args = ["--version", "a", "b", "--version", "c", "d"];
    assert_eq!(args.map(run), [0, 5, 6, 0, 7, 7].map(Some));
}

#[test]
fn acaba_con_el_codigo_del_guion() {
    for (script, code) in [
        (vec![], 0),
        (vec![Order::Exit(0)], 0),
        (vec![Order::Exit(255)], 255),
        (vec![Order::Die(7)], 7),
    ] {
        let finished = run(script);
        assert_eq!(finished.code, Some(code));
        assert_eq!((finished.output, finished.errors.as_str()), (vec![], ""));
    }
}

#[test]
fn un_guion_mal_escrito_dice_su_linea_y_no_ejecuta_nada() {
    let start = |text: &str, arg: &str| -> Finished {
        Agent::start_with(Script::default(), |file| {
            std::fs::write(file.path(), text).unwrap();
            let mut command = command();
            command.arg(arg);
            command
        })
        .finish()
    };
    for (text, arg, expected) in [
        (
            "write hola\n\nsleep mucho\n",
            "guion.txt",
            "fake-agent: guion.txt: línea 3: MS de `sleep` es un número de 0 a 120000, no `mucho`",
        ),
        ("pid", "otro.txt", "fake-agent: otro.txt: "),
        ("pid", "--hola", "fake-agent: --hola: "),
    ] {
        let finished = start(text, arg);
        assert_eq!(finished.code, Some(121));
        assert!(finished.errors.starts_with(expected), "{}", finished.errors);
        assert_eq!(finished.output, b"");
    }

    let output = command().stdin(Stdio::null()).output().unwrap();
    assert_eq!(output.status.code(), Some(121));
    assert!(String::from_utf8_lossy(&output.stderr).contains("`--help`"));
}

#[test]
fn la_ayuda_es_la_del_modulo() {
    let output = command()
        .arg("--help")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(String::from_utf8(output.stdout).unwrap(), HELP);
    assert!(HELP.contains(LIFETIME_VAR));
}

#[test]
fn se_queda_vivo_hasta_que_lo_matan() {
    let mut agent = Agent::start([Order::Write("listo".into()), Order::Hang]);
    agent.wait_text("listo");
    agent.close_input();
    std::thread::sleep(Duration::from_millis(200));
    assert!(agent.is_running());
    agent.kill();
    let finished = agent.finish();
    assert_eq!(finished.output, b"listo");
    assert_ne!(finished.code, Some(0));
}

/// El límite que evita que un test que falla deje procesos: vale también para
/// uno parado leyendo, para otro parado escribiendo en una salida que nadie
/// lee y para los hijos, que son un `--hang`.
#[test]
fn nadie_vive_mas_que_su_limite() {
    let files = [Order::Hang, Order::Read(None), Order::Flood(100)]
        .map(|order| Script::from([order]).save_temp().unwrap());
    let start = Instant::now();
    let children: Vec<_> = files
        .iter()
        .map(|file| file.path())
        .chain(["--hang".into()])
        .map(|arg| {
            command()
                .arg(arg)
                .env(LIFETIME_VAR, "300")
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .unwrap()
        })
        .collect();
    let codes: Vec<_> = children
        .into_iter()
        .map(|mut child| {
            // Sin leerle la salida ni cerrarle la entrada, como haría `wait`.
            while matches!(child.try_wait(), Ok(None)) && start.elapsed() < LIMIT {
                std::thread::sleep(Duration::from_millis(5));
            }
            let _ = child.kill();
            child.wait().ok().and_then(|status| status.code())
        })
        .collect();
    assert_eq!(codes, [Some(120); 4]);
    assert!(start.elapsed() >= Duration::from_millis(300));

    for value in ["", "mucho", "120001"] {
        let output = command()
            .arg("--hang")
            .env(LIFETIME_VAR, value)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(121), "{value}");
        let errors = String::from_utf8_lossy(&output.stderr);
        assert!(errors.contains("de 0 a 120000"), "{errors}");
    }
}

#[test]
fn el_hijo_sigue_vivo_cuando_el_acaba() {
    for detached in [false, true] {
        let mut agent = Agent::start([
            Order::Child { detached },
            Order::Read(Some("\n".into())),
            Order::Exit(6),
        ]);
        let pid = agent.wait_report("el hijo", |report| match report {
            Report::Child(pid) => Some(Ok(*pid)),
            Report::ChildFailed(code) => Some(Err(*code)),
            _ => None,
        });
        let pid = match pid {
            Ok(pid) => pid,
            // `cargo test` mete a sus procesos en un job que no deja salir;
            // cargo-nextest, no (medido el 2026-12-22). Vale solo porque aquí
            // `fake-agent` no tiene un job propio, que es el que decidiría. El
            // error 5 es `ERROR_ACCESS_DENIED`.
            Err(5) if cfg!(windows) && detached && std::env::var_os("NEXTEST").is_none() => {
                continue;
            }
            Err(code) => panic!("con detached = {detached}, falla con el error {code}"),
        };
        assert_ne!(pid, agent.pid());
        assert!(is_alive(pid));
        agent.send(b"\n");
        while agent.is_running() {
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(is_alive(pid), "con detached = {detached}");
        // El hijo pegado al terminal se queda con la salida, y el suelto no,
        // salvo en Windows, donde la heredan los dos.
        if detached && cfg!(unix) {
            agent.wait_for("el fin de la salida", |_| {
                (!agent.output_is_open()).then_some(())
            });
        } else {
            assert!(agent.output_is_open());
        }
        // Lo mata, como hace también cuando un test falla.
        assert_eq!(agent.finish().code, Some(6));
        wait_gone(pid);
    }
}

#[test]
fn un_test_que_falla_no_deja_procesos() {
    let (sender, receiver) = std::sync::mpsc::channel();
    let failure = std::thread::spawn(move || {
        let agent = Agent::start([Order::Child { detached: false }, Order::Hang]);
        let child = agent.wait_report("el hijo", |report| match report {
            Report::Child(pid) => Some(*pid),
            _ => None,
        });
        sender.send([agent.pid(), child]).unwrap();
        panic!("este fallo es a propósito");
    })
    .join();
    assert!(failure.is_err());
    receiver.recv().unwrap().into_iter().for_each(wait_gone);
}

/// En Windows, instalar el manejador es lo único que se puede ver sin una
/// consola a la que mandarle Ctrl+C.
#[test]
fn se_puede_cambiar_lo_que_hace_con_ctrl_c() {
    let finished = run([
        Order::OnCtrlC(CtrlC::Exit(9)),
        Order::OnCtrlC(CtrlC::Ignore),
        Order::Exit(2),
    ]);
    assert_eq!((finished.code, finished.errors.as_str()), (Some(2), ""));
}

/// En Unix, Ctrl+C es una señal, y se puede mandar sin un terminal.
#[cfg(unix)]
mod ctrl_c {
    use super::*;
    use std::process::Command;

    fn interrupt(agent: &Agent) {
        let status = Command::new("kill")
            .args(["-INT", &agent.pid().to_string()])
            .status()
            .unwrap();
        assert!(status.success());
    }

    fn ready(orders: impl IntoIterator<Item = Order>) -> Agent {
        let script: Vec<Order> = orders
            .into_iter()
            .chain([
                Order::Write("listo".into()),
                Order::Read(Some("\n".into())),
                Order::Exit(4),
            ])
            .collect();
        let agent = Agent::start(script);
        agent.wait_text("listo");
        agent
    }

    #[test]
    fn lo_ignora_y_dice_que_llego() {
        // Lo último que pide el guion es lo que vale.
        let mut agent = ready([
            Order::OnCtrlC(CtrlC::Exit(9)),
            Order::OnCtrlC(CtrlC::Ignore),
        ]);
        for count in 1..=2 {
            interrupt(&agent);
            agent.wait_report("el Ctrl+C", |report| {
                (*report == Report::CtrlC(count)).then_some(())
            });
        }
        agent.send(b"\n");
        assert_eq!(agent.finish().code, Some(4));
    }

    #[test]
    fn sale_con_su_codigo() {
        let agent = ready([Order::OnCtrlC(CtrlC::Exit(9))]);
        interrupt(&agent);
        assert_eq!(agent.finish().code, Some(9));
    }

    #[test]
    fn sin_pedir_nada_lo_mata() {
        let agent = ready([]);
        interrupt(&agent);
        // Lo mató una señal: no hay código.
        assert_eq!(agent.finish().code, None);
    }
}
