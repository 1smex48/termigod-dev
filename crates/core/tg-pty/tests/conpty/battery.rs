//! La batería de S4 (`docs/decisions/0003-s4-conpty.md`) con los tres shells de
//! verdad dentro del pseudoterminal. Lo que mira o escribe desde dentro es
//! `fake-agent`, lanzado con una orden que se escribe en el prompt.
//!
//! Aquí se prueba el shell en medio; `tg-pty` con un solo programa está en los
//! demás módulos. El caso `claude` de S4 no va: ningún test lanza un agente.

use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use tg_pty::{ClosePolicy, CommandSpec, GridSize};
use tg_testkit::fake_agent::{self, FloodCheck, FloodSummary, Order, Report, write_flood};

use crate::shell::{Home, Shell, Tab};
use crate::support::{
    AT_ONCE, BY_CONSOLE, KILLED, Session, Watched, contains, is_part, launch_outsider,
    part_variables,
};

/// Cada prueba, en los tres.
macro_rules! in_every_shell {
    ($($test:ident)*) => {
        mod pwsh { $(#[test] fn $test() { super::$test(super::Shell::Pwsh); })* }
        mod cmd { $(#[test] fn $test() { super::$test(super::Shell::Cmd); })* }
        mod git_bash { $(#[test] fn $test() { super::$test(super::Shell::Bash); })* }
    };
}

in_every_shell! {
    orden_2026
    consulta_2026
    kitty_salida
    kitty_entrada
    shift_enter_win32
    salida_eof
    redimensionar
    matar
    cierre_sin_lector
    volcado
    volcado_shell
    ctrl_c
    carpeta
    orden_con_comillas
    cierre_en_el_prompt
}

fn orden_2026(shell: Shell) {
    let mut tab = Tab::open(shell);
    tab.run([
        Order::SyncBegin,
        Order::Write("dentro".into()),
        Order::SyncEnd,
        Order::Write("fuera".into()),
    ]);
    assert_shows(&tab.output(), b"\x1b[?2026hdentro\x1b[?2026lfuera");
}

fn consulta_2026(shell: Shell) {
    let mut tab = Tab::open(shell);
    tab.agent([Order::Query {
        timeout_ms: 60_000,
        bytes: b"\x1b[?2026$p".into(),
    }]);
    tab.session.wait_text("\x1b[?2026$p");
    tab.session.send(b"\x1b[?2026;2$y");
    let reply = tab.wait_report("la respuesta", |report| match report {
        Report::Reply { bytes, .. } | Report::NoReply { bytes, .. } => Some(bytes.clone()),
        _ => None,
    });
    assert_eq!(reply, b"\x1b[?2026;2$y");
}

fn kitty_salida(shell: Shell) {
    let mut tab = Tab::open(shell);
    tab.run([
        Order::KittyPush(1),
        Order::Write(b"\x1b[?u".into()),
        Order::KittyPop,
    ]);
    assert_shows(&tab.output(), b"\x1b[>1u\x1b[?u\x1b[<u");
}

fn kitty_entrada(shell: Shell) {
    // La respuesta a `ESC[?u`, Mayús+Intro, Ctrl+A, Esc y soltar una A.
    let keys = b"\x1b[?1u\x1b[13;2u\x1b[97;5u\x1b[27u\x1b[97;1:3u";
    let mut tab = Tab::open(shell);
    tab.agent([
        Order::Raw,
        Order::Write("crudo".into()),
        Order::Read(Some(b"\x1b[97;1:3u".into())),
    ]);
    tab.session.wait_text("crudo");
    tab.session.send(keys);
    tab.wait_prompt();
    assert_eq!(tab.session.received(), keys);
}

/// Mayús+Intro como lo manda un terminal que ha entendido `ESC[?9001h`: al
/// pulsar y al soltar.
const SHIFT_ENTER: &[u8] = b"\x1b[13;28;13;1;16;1_\x1b[13;28;13;0;16;1_";

fn shift_enter_win32(shell: Shell) {
    const SHIFT: u32 = 0x10;
    const CTRL: u32 = 0x08;
    let mut tab = Tab::open(shell);
    tab.agent([Order::Write("teclas".into()), Order::Keys]);
    tab.session.wait_text("teclas");
    tab.session.send(SHIFT_ENTER);
    // Ctrl+D, que acaba `keys`.
    tab.session.send(b"\x1b[68;32;4;1;8;1_");
    tab.wait_prompt();
    let reports = tab.reports().into_iter();
    let mut keys: Vec<_> = reports
        .filter_map(|report| match report {
            Report::Key {
                virtual_key,
                unit,
                modifiers,
                down,
            } => Some((virtual_key, unit, modifiers, down)),
            _ => None,
        })
        .collect();
    // Delante puede ir el Intro de la orden, al soltarlo.
    if keys[0] == (0x0d, 0x0d, 0, false) {
        keys.remove(0);
    }
    assert_eq!(
        keys,
        [
            (0x0d, 0x0d, SHIFT, true),
            (0x0d, 0x0d, SHIFT, false),
            (0x44, 0x04, CTRL, true)
        ]
    );
}

/// Lo que da sentido a la prueba anterior: el editor de línea de PowerShell
/// abre otra línea con Mayús+Intro, y ejecuta las dos con Intro.
#[test]
fn con_shift_enter_psreadline_abre_otra_linea() {
    let mut tab = Tab::open(Shell::Pwsh);
    tab.session.send(b"'u' + 'no'");
    tab.session.send(SHIFT_ENTER);
    tab.enter("'d' + 'os'");
    tab.wait_prompt();
    // Con dos órdenes habría un prompt entre las dos.
    assert_shows(&tab.output(), b"uno\r\ndos\r\n");
}

fn salida_eof(shell: Shell) {
    let mut tab = Tab::open(shell);
    tab.enter("exit 5");
    assert_eq!(tab.session.finish(), Some(5));
    // Lo que se escribe acaba en el historial de la carpeta temporal, y no en
    // el del usuario.
    if let Some(file) = shell.history() {
        let history = fs::read_to_string(tab.home.dir().join(file)).unwrap();
        assert_eq!(history.trim_end(), "exit 5");
    }
}

/// Los dos cambios, con un programa en marcha. En el prompt no: lo que se le
/// escribe a Git Bash justo después puede perderse o quedarse sin leer (nota
/// 0003).
fn redimensionar(shell: Shell) {
    let mut tab = Tab::open(shell);
    let wait_size = |tab: &Tab, size| {
        tab.wait_report("el tamaño", |report| {
            (*report == Report::Size(Some(size))).then_some(())
        });
    };
    let mut before = (120, 30);
    for (cols, rows) in [(100, 40), (90, 20)] {
        tab.agent([Order::Pid, Order::WatchSize(60_000)]);
        let program = tab.program();
        // El segundo programa nace con el tamaño que dejó el primero.
        wait_size(&tab, before);
        let size = GridSize::new(cols, rows).unwrap();
        tab.session.pty().resize(size).unwrap();
        before = (cols, rows);
        wait_size(&tab, before);
        // Al soltarlo lo mata.
        drop(program);
        tab.wait_prompt();
    }
}

fn matar(shell: Shell) {
    let mut tab = Tab::open(shell);
    tab.agent([Order::Pid, Order::Child { detached: false }, Order::Hang]);
    let child = tab.session.child();
    let program = tab.program();
    tab.session.pty().kill().unwrap();
    assert_eq!(tab.session.finish(), Some(KILLED));
    assert_eq!(program.wait_gone(), KILLED);
    assert_eq!(child.wait_gone(), KILLED);
}

/// Con `flood 100`, que no cabe entre el programa y este proceso: cuando nadie
/// lee se queda parado escribiendo.
fn cierre_sin_lector(shell: Shell) {
    for policy in [ClosePolicy::LeaveDetached, ClosePolicy::KillTree] {
        let mut tab = Tab::open_with(shell, |spec| spec.on_close = policy);
        tab.session.stop_reading_after(1 << 20);
        tab.agent([Order::Pid, Order::Flood(100)]);
        tab.session.wait_not_reading();
        let program = tab.program();
        let start = Instant::now();
        tab.session.pty().close().unwrap();
        assert!(start.elapsed() < AT_ONCE, "{policy:?}");
        if policy == ClosePolicy::KillTree {
            // Muere todo sin que nadie lea.
            assert_eq!(program.wait_gone(), KILLED);
            assert_eq!(tab.session.wait_exit().code(), Some(KILLED));
            tab.session.read_again();
        } else {
            // El aviso llega en cuanto alguien lee.
            tab.session.read_again();
            assert_eq!(program.wait_gone(), BY_CONSOLE);
            assert_eq!(tab.session.wait_exit().code(), Some(BY_CONSOLE));
        }
        tab.session.wait_end();
    }
}

/// Qué dice [`FloodCheck`] de `output`.
fn check(output: &[u8]) -> FloodSummary {
    let mut check = FloodCheck::default();
    check.feed(output);
    check.finish()
}

/// 8 MiB: 2.048 veces lo que cabe en la tubería y 256 veces lo que hace falta
/// para ver el fallo de [`volcado_shell`] en Git Bash. Con 100 lo prueba
/// `stream::llegan_enteros_100_mib`, sin shell.
fn volcado(shell: Shell) {
    let mut tab = Tab::open(shell);
    tab.run([Order::Flood(8)]);
    assert_eq!(check(&tab.output()).problem(8), None);
}

/// Lo que escribe el shell, y no un programa.
///
/// Git Bash es un **fallo conocido**, que no es del pseudoterminal: al escribir
/// en una consola pierde el último byte de cada 32 KiB (nota 0003). Si este test
/// falla porque ya no pierde nada, hay que quitarlo de aquí y de la nota.
fn volcado_shell(shell: Shell) {
    // En Git Bash, algo más de uno de esos bloques. `type` y el `cat` de PowerShell
    // van línea a línea y, con todos los núcleos ocupados, a unas diez por
    // segundo: a esos, para llenar dos veces la tubería, que es de 4 KiB.
    let count = if shell == Shell::Bash { 520 } else { 130 };
    let mut text = Vec::new();
    write_flood(1, |block| {
        text.extend_from_slice(block);
        Ok(())
    })
    .unwrap();
    let lines = text.split_inclusive(|&byte| byte == b'\n');
    let text = lines.take(count as usize).collect::<Vec<_>>().concat();
    let blocks = text.len() as u64 / (32 * 1024);
    let mut tab = Tab::open(shell);
    fs::write(tab.folder.join("v.txt"), text).unwrap();

    let command = if shell == Shell::Cmd { "type" } else { "cat" };
    tab.enter(&format!("{command} v.txt"));
    tab.wait_prompt();
    let summary = check(&tab.output());
    if shell == Shell::Bash {
        let lost = count - summary.lines;
        assert_ne!(lost, 0, "Git Bash ya no pierde nada: {summary}");
        assert!(lost <= blocks && summary.repeated == 0, "{summary}");
    } else {
        // Todas, una vez, en orden y sin nada en medio.
        let got = (
            summary.lines,
            summary.next,
            summary.repeated,
            summary.inside,
        );
        assert_eq!(got, (count, count, 0, 0), "{summary}");
    }
}

/// Ctrl+C corta el programa, y el shell sigue.
///
/// PowerShell 7.6.11 se cae él solo una de cada cien veces, con «The
/// CancellationTokenSource has been disposed»: atiende a Ctrl+C mientras ve que
/// el programa ya ha acabado (nota 0003). Entonces se repite.
fn ctrl_c(shell: Shell) {
    /// El código de una excepción de .NET que no atiende nadie.
    const CRASHED: i32 = 0xe043_4352_u32 as i32;
    for _ in 0..5 {
        let mut tab = Tab::open(shell);
        tab.agent([Order::Pid, Order::Hang]);
        let program = tab.program();
        tab.session.send(b"\x03");
        program.wait_gone();
        if !tab.prompt_or_end() {
            assert_eq!((shell, tab.session.finish()), (Shell::Pwsh, Some(CRASHED)));
            continue;
        }
        // El prompt solo no basta: el shell también atiende a Ctrl+C, y si escribe
        // dos, el segundo no es el de esta orden.
        tab.agent([Order::Write("sigue".into())]);
        tab.session.wait_text("sigue");
        tab.wait_prompt();
        tab.enter("exit 5");
        assert_eq!(tab.session.finish(), Some(5));
        return;
    }
    panic!("se ha caído las cinco veces");
}

/// Una carpeta con espacios, tildes y signos del shell, dada con el prefijo
/// `\\?\` de `Path::canonicalize`. Con él, `cmd` se va a la de Windows y a
/// PowerShell le falla `cd ..`.
fn carpeta(shell: Shell) {
    let mut tab = Tab::open_with(shell, |spec| {
        spec.cwd = fs::canonicalize(&spec.cwd).unwrap();
        assert!(spec.cwd.to_str().unwrap().starts_with(r"\\?\"));
    });
    let here = |tab: &mut Tab| {
        tab.run([Order::Cwd]);
        tab.wait_report("la carpeta", |report| match report {
            Report::Cwd(dir) => Some(PathBuf::from(str::from_utf8(dir).unwrap())),
            _ => None,
        })
    };
    let first = here(&mut tab);
    assert!(!first.to_str().unwrap().starts_with(r"\\"), "{first:?}");
    assert_same(&first, &tab.folder);

    // Otra, subiendo.
    tab.folder.set_file_name("ñ (a) & b");
    fs::create_dir(&tab.folder).unwrap();
    tab.enter(r#"cd "../ñ (a) & b""#);
    tab.wait_prompt();
    let second = here(&mut tab);
    assert_same(&second, &tab.folder);
}

/// La misma carpeta. Windows puede dar una ruta con los nombres cortos.
#[track_caller]
fn assert_same(got: &Path, expected: &Path) {
    let real = |path: &Path| fs::canonicalize(path).unwrap();
    assert_eq!(real(got), real(expected));
}

/// Una sola orden, sin prompt, con una ruta con espacios dentro y con las
/// comillas de cada uno. Con `cmd` es un `.cmd`, que no se puede lanzar de otra
/// forma.
fn orden_con_comillas(shell: Shell) {
    let home = Home::new();
    let folder = home.folder();
    fs::write(folder.join("un guion.txt"), "cwd\nexit 7\n").unwrap();
    let program = shell.program();
    let command = match shell {
        // `cmd /s` quita la primera comilla y la última, y deja lo demás como
        // está. Sin `/s` decide según lo que lleve la ruta.
        Shell::Cmd => {
            let batch = folder.join("un guion (ñandú) & más.cmd");
            fs::write(&batch, "@fake-agent %1\r\n@exit /b %errorlevel%\r\n").unwrap();
            CommandSpec::Line {
                program,
                line: format!(
                    r#"cmd.exe /d /s /c ""{}" "un guion.txt"""#,
                    batch.display()
                )
                .into(),
            }
        }
        Shell::Pwsh => CommandSpec::Line {
            program,
            line: r#"pwsh.exe -NoLogo -NoProfile -Command "fake-agent \"un guion.txt\"; exit $LASTEXITCODE""#
                .into(),
        },
        // Las que pone `tg-pty`.
        Shell::Bash => CommandSpec::Args {
            program,
            args: [
                "--noprofile",
                "--norc",
                "-c",
                r#"fake-agent "un guion.txt"; exit $?"#,
            ]
            .map(Into::into)
            .into(),
        },
    };
    let mut session = Session::open(home.spec(command)).unwrap();
    assert_eq!(session.finish(), Some(7));
    assert!(matches!(session.reports()[..], [Report::Cwd(_)]));
}

/// Una pestaña con el shell esperando una orden, y con un programa detrás que no
/// usa el terminal, como uno con ventana. Si este proceso está para lanzarlo, lo
/// lanza y no hay pestaña.
fn with_outsider(shell: Shell) -> Option<(Tab, Watched)> {
    // Con el nombre de un test vale para todos.
    const PART: &str = "battery::cmd::cierre_en_el_prompt";
    const AGENT: &str = "TG_PTY_TEST_AGENTE";
    if is_part(PART, "dentro") {
        // Se acaba sin esperarlo, y el shell vuelve a su prompt.
        drop(launch_outsider(std::env::var_os(AGENT).unwrap()));
        return None;
    }
    let mut tab = Tab::open_with(shell, |spec| {
        spec.env.extend(part_variables(PART, "dentro"));
        let agent = fake_agent::path().unwrap();
        spec.env.push((AGENT.into(), agent.into()));
        // Este binario, con un nombre corto y en el `PATH`.
        let home = spec.cwd.parent().unwrap();
        fs::copy(std::env::current_exe().unwrap(), home.join("t.exe")).unwrap();
        let path = spec.env.iter_mut().find(|(name, _)| name == "PATH");
        let (_, path) = path.unwrap();
        path.push(";");
        path.push(home);
    });
    // Basta un trozo del nombre, mientras no lo lleve otro test.
    tab.enter("t cmd::cierre_en");
    let outsider = Watched::open(tab.session.said_number("otro")).unwrap();
    tab.wait_prompt();
    Some((tab, outsider))
}

/// En Git Bash el shell acaba igual, pero **el fin de flujo no llega mientras
/// viva ese programa**: MSYS se lo lanza con los handles de la consola
/// heredados, y con ellos retiene al anfitrión. Si este test falla porque ya
/// llega, hay que quitarlo de aquí, de la nota 0003 y de
/// [`ClosePolicy::LeaveDetached`].
fn cierre_en_el_prompt(shell: Shell) {
    let Some((mut tab, outsider)) = with_outsider(shell) else {
        return;
    };
    tab.session.pty().close().unwrap();
    assert_eq!(tab.session.wait_exit().code(), Some(BY_CONSOLE));
    if shell == Shell::Bash {
        // En los otros dos llega en unos milisegundos.
        assert_no_end(&tab);
        // Lo trae `kill`, y no se lleva por delante el programa.
        tab.session.pty().kill().unwrap();
    }
    tab.session.wait_end();
    assert!(outsider.is_alive());
}

/// Al revés pasa lo mismo: matar solo no lo trae, y cerrar después, sí. Si falla
/// porque ya llega, hay que quitarlo también de [`Pty::kill`](tg_pty::Pty::kill).
#[test]
fn en_git_bash_matar_no_trae_el_fin_de_flujo_hasta_cerrar() {
    let (mut tab, outsider) = with_outsider(Shell::Bash).unwrap();
    tab.session.pty().kill().unwrap();
    assert_eq!(tab.session.wait_exit().code(), Some(KILLED));
    assert_no_end(&tab);
    tab.session.pty().close().unwrap();
    tab.session.wait_end();
    assert!(outsider.is_alive());
}

#[track_caller]
fn assert_no_end(tab: &Tab) {
    thread::sleep(Duration::from_millis(300));
    assert!(!tab.session.has_ended(), "ya llega el fin de flujo");
}

#[track_caller]
fn assert_shows(output: &[u8], expected: &[u8]) {
    let show = tg_testkit::show;
    assert!(
        contains(output, expected),
        "no está «{}» en «{}»",
        show(expected),
        show(output)
    );
}
