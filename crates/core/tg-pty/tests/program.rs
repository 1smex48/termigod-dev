//! Un programa sin terminal, con todo lo que lanza: que al acabar, al matarlo y al
//! soltarlo no quede ninguno.
//!
//! No usa ConPTY ni un pseudoterminal: solo procesos. Que tampoco quede ninguno si a quien
//! lo lanza lo matan mientras lo hace se prueba con los terminales, en
//! `tests/conpty/killed.rs`.
#![allow(unsafe_code)]

#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::fs::{self, File};
    use std::io::{self, Read};
    use std::path::{Path, PathBuf};
    use std::process::{Command, ExitStatus, Stdio};
    use std::thread;
    use std::time::{Duration, Instant};

    use tg_pty::{CommandSpec, Program, ProgramSpec};
    use tg_testkit::fake_agent::{
        self, LIFETIME_MS, LIFETIME_VAR, Order, REPORTS_VAR, Report, Script, ScriptFile, reports,
    };

    /// De sobra para que pase algo, también en una máquina cargada, y la mitad de lo
    /// que vive `fake-agent`: si acaba solo, el test ya ha fallado.
    const LIMIT: Duration = Duration::from_secs(60);
    const _: () = assert!(LIMIT.as_millis() * 2 <= LIFETIME_MS as u128);

    /// Un guion de `fake-agent`, y el archivo en el que deja sus avisos.
    struct Fake {
        script: ScriptFile,
    }

    impl Fake {
        fn new(orders: impl Into<Vec<Order>>) -> Self {
            let script = Script::from(orders).save_temp().unwrap();
            Self { script }
        }

        fn reports_file(&self) -> PathBuf {
            self.script.dir().join("avisos")
        }

        fn spec(&self) -> ProgramSpec {
            let mut env: Vec<_> = std::env::vars_os().collect();
            env.retain(|(name, _)| name != LIFETIME_VAR);
            env.push((REPORTS_VAR.into(), self.reports_file().into()));
            ProgramSpec {
                command: CommandSpec::Args {
                    program: fake_agent::path().unwrap(),
                    args: vec![self.script.name().into()],
                },
                cwd: self.script.dir().into(),
                env,
                stdin: None,
                stdout: None,
                stderr: None,
            }
        }

        fn spawn(&self) -> Program {
            Program::spawn(self.spec()).unwrap()
        }

        /// Espera al primer aviso que valga para `pick`.
        fn wait_report<T>(&self, pick: impl Fn(&Report) -> Option<T>) -> T {
            wait("un aviso", || {
                let text = std::fs::read(self.reports_file()).unwrap_or_default();
                reports(&text).iter().find_map(&pick)
            })
        }

        /// El identificador de un proceso suyo, ya en marcha.
        fn wait_pid(&self) -> u32 {
            self.wait_report(|report| match report {
                Report::Pid(pid) => Some(*pid),
                _ => None,
            })
        }

        fn wait_child(&self) -> u32 {
            self.wait_report(|report| match report {
                Report::Child(pid) => Some(*pid),
                Report::ChildFailed(error) => panic!("el hijo no arrancó: {error}"),
                _ => None,
            })
        }
    }

    /// Espera a que `ready` dé algo.
    #[track_caller]
    fn wait<T>(what: &str, mut ready: impl FnMut() -> Option<T>) -> T {
        let start = Instant::now();
        loop {
            if let Some(value) = ready() {
                return value;
            }
            assert!(start.elapsed() < LIMIT, "no llega {what}");
            thread::sleep(Duration::from_millis(5));
        }
    }

    #[track_caller]
    fn wait_exit(program: &mut Program) -> ExitStatus {
        wait("el final del programa", || program.try_wait().unwrap())
    }

    /// Un proceso, que se puede mirar aunque ya haya acabado.
    #[cfg(windows)]
    struct Watched(std::os::windows::io::OwnedHandle);

    #[cfg(windows)]
    impl Watched {
        fn new(pid: u32) -> Self {
            use std::os::windows::io::{FromRawHandle, OwnedHandle};
            use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE};
            // SAFETY: solo recibe números, y da un handle nuevo o nulo.
            let raw = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) };
            assert!(!raw.is_null(), "no se puede abrir el proceso {pid}");
            // SAFETY: es nuevo y no lo tiene nadie más.
            Self(unsafe { OwnedHandle::from_raw_handle(raw) })
        }

        fn is_alive(&self) -> bool {
            use std::os::windows::io::AsRawHandle;
            use windows_sys::Win32::Foundation::WAIT_TIMEOUT;
            use windows_sys::Win32::System::Threading::WaitForSingleObject;
            // SAFETY: el handle está abierto.
            unsafe { WaitForSingleObject(self.0.as_raw_handle(), 0) == WAIT_TIMEOUT }
        }
    }

    #[cfg(unix)]
    struct Watched(rustix::process::Pid);

    #[cfg(unix)]
    impl Watched {
        fn new(pid: u32) -> Self {
            Self(rustix::process::Pid::from_raw(pid.try_into().unwrap()).unwrap())
        }

        /// Uno que ha acabado y que nadie ha recogido cuenta como vivo: lo recoge el
        /// sistema cuando se queda sin padre, y puede tardar un momento.
        fn is_alive(&self) -> bool {
            rustix::process::test_kill_process(self.0).is_ok()
        }
    }

    #[track_caller]
    fn wait_gone(watched: &Watched, who: &str) {
        wait(&format!("la muerte de {who}"), || {
            (!watched.is_alive()).then_some(())
        });
    }

    #[test]
    fn dice_como_acabo() {
        let fake = Fake::new([Order::Exit(3)]);
        let mut program = fake.spawn();
        assert_eq!(wait_exit(&mut program).code(), Some(3));
        // Preguntar otra vez da lo mismo.
        assert_eq!(program.try_wait().unwrap().unwrap().code(), Some(3));
    }

    #[test]
    fn mientras_sigue_vivo_no_dice_nada_y_no_espera() {
        let fake = Fake::new([Order::Pid, Order::Hang]);
        let mut program = fake.spawn();
        let watched = Watched::new(fake.wait_pid());
        assert_eq!(program.try_wait().unwrap(), None);
        assert!(watched.is_alive());
    }

    #[test]
    fn al_matarlo_mueren_el_y_su_hijo() {
        let fake = Fake::new([Order::Pid, Order::Child { detached: false }, Order::Hang]);
        let mut program = fake.spawn();
        let (parent, child) = (fake.wait_pid(), fake.wait_child());
        let (parent, child) = (Watched::new(parent), Watched::new(child));
        program.kill();
        // Ya no está: `kill` espera.
        assert!(!parent.is_alive());
        assert!(!program.try_wait().unwrap().unwrap().success());
        wait_gone(&child, "el hijo");
        // Matarlo otra vez no hace nada.
        program.kill();
    }

    #[test]
    fn al_soltarlo_mueren_el_y_su_hijo() {
        let fake = Fake::new([Order::Pid, Order::Child { detached: false }, Order::Hang]);
        let program = fake.spawn();
        let (parent, child) = (fake.wait_pid(), fake.wait_child());
        let (parent, child) = (Watched::new(parent), Watched::new(child));
        drop(program);
        assert!(!parent.is_alive());
        wait_gone(&child, "el hijo");
    }

    /// Un hijo que se queda en marcha cuando el programa acaba bien no lo ve nadie.
    #[test]
    fn lo_que_deja_en_marcha_al_acabar_muere() {
        // Acaba cuando se le cierra la entrada, ya con el hijo a la vista.
        let (input, ours) = io::pipe().unwrap();
        let fake = Fake::new([
            Order::Child { detached: false },
            Order::Read(None),
            Order::Exit(0),
        ]);
        let mut spec = fake.spec();
        spec.stdin = Some(input.into());
        let mut program = Program::spawn(spec).unwrap();
        let child = Watched::new(fake.wait_child());
        assert!(child.is_alive());
        drop(ours);
        assert!(wait_exit(&mut program).success());
        wait_gone(&child, "el hijo");
    }

    /// En Windows, el job no deja salir a nadie.
    #[cfg(windows)]
    #[test]
    fn un_hijo_no_puede_soltarse() {
        let fake = Fake::new([Order::Child { detached: true }, Order::Exit(0)]);
        let mut program = fake.spawn();
        let error = fake.wait_report(|report| match report {
            Report::ChildFailed(error) => Some(*error),
            Report::Child(pid) => panic!("se ha soltado el {pid}"),
            _ => None,
        });
        assert_eq!(error, 5);
        assert!(wait_exit(&mut program).success());
    }

    /// En Unix, el hijo suelto está en otro grupo de procesos, pero en la misma
    /// sesión, que es lo que se mata.
    #[cfg(unix)]
    #[test]
    fn al_matarlo_muere_tambien_un_hijo_de_otro_grupo() {
        let fake = Fake::new([Order::Child { detached: true }, Order::Hang]);
        let mut program = fake.spawn();
        let child = Watched::new(fake.wait_child());
        program.kill();
        wait_gone(&child, "el hijo suelto");
    }

    /// Sin terminal, el programa no puede preguntar nada en el de quien abrió la app.
    #[cfg(unix)]
    #[test]
    fn tiene_su_propia_sesion() {
        use rustix::process::getsid;
        let fake = Fake::new([Order::Pid, Order::Hang]);
        let _program = fake.spawn();
        let Watched(pid) = Watched::new(fake.wait_pid());
        assert_eq!(getsid(Some(pid)).unwrap(), pid);
    }

    /// La variable que le dice a este binario qué parte de qué test le toca.
    const PART_VAR: &str = "TG_PTY_TEST_PARTE";

    fn is_part(test: &str) -> bool {
        std::env::var(PART_VAR).is_ok_and(|part| part == test)
    }

    /// Los argumentos con los que este binario ejecuta solo `test`.
    fn part_args(test: &str) -> [&str; 5] {
        [test, "--exact", "--nocapture", "--test-threads=1", "--"]
    }

    /// Lo que escribe un programa en su salida mientras alguien la tenga abierta.
    fn read_all(mut from: impl Read) -> String {
        let mut all = Vec::new();
        from.read_to_end(&mut all).unwrap();
        String::from_utf8(all).unwrap()
    }

    /// Lo que dice [`tell`], sin lo que añade el arnés de tests.
    fn told(output: &str) -> Vec<&str> {
        let told = output.lines().filter(|line| line.starts_with("dice: "));
        told.collect()
    }

    /// Dice sus argumentos, qué programa es, su carpeta y su entorno.
    fn tell() {
        // En una línea y en ASCII, lleve lo que lleve.
        let say = |what: &str, text: OsString| println!("dice: {what} {text:?}");
        println!();
        for arg in std::env::args_os() {
            say("argumento", arg);
        }
        say("programa", std::env::current_exe().unwrap().into());
        say("carpeta", std::env::current_dir().unwrap().into());
        for (name, value) in std::env::vars_os() {
            say("variable", name);
            say("vale", value);
        }
    }

    #[cfg(windows)]
    fn own_line() -> OsString {
        use std::os::windows::ffi::OsStringExt;
        use windows_sys::Win32::System::Environment::GetCommandLineW;
        // SAFETY: Windows da la línea de este proceso, acabada en cero, que vive
        // tanto como él.
        unsafe {
            let line = GetCommandLineW();
            let len = (0..).take_while(|&index| *line.add(index) != 0).count();
            OsString::from_wide(std::slice::from_raw_parts(line, len))
        }
    }

    /// Una carpeta temporal con espacios, tildes y `&`.
    fn odd_folder(fake: &Fake) -> PathBuf {
        let folder = fake.script.dir().join("mi carpeta (ñandú) & más");
        fs::create_dir(&folder).unwrap();
        folder
    }

    /// Lo que dice [`tell`] con `ours`, y con `theirs`, que tiene que ser lo mismo lanzado
    /// por la biblioteca estándar.
    #[track_caller]
    fn assert_same(command: CommandSpec, cwd: &Path, env: &[(&str, &str)], mut theirs: Command) {
        let mut all: Vec<_> = std::env::vars_os().collect();
        all.extend(env.iter().map(|&(name, value)| (name.into(), value.into())));
        let (from, into) = io::pipe().unwrap();
        let mut program = Program::spawn(ProgramSpec {
            command,
            cwd: cwd.into(),
            env: all.clone(),
            stdin: None,
            stdout: Some(into.into()),
            stderr: None,
        })
        .unwrap();
        let ours = read_all(from);
        assert!(wait_exit(&mut program).success(), "{ours}");
        let theirs = theirs
            .current_dir(cwd)
            .env_clear()
            .envs(all)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let theirs = read_all(&*theirs.stdout);
        let (ours, theirs) = (told(&ours), told(&theirs));
        assert!(ours.len() > env.len() * 2, "{ours:?}");
        // Solo lo que cambia: lo demás es el entorno entero de quien pasa los tests.
        let only = |these: &[&str], those: &[&str]| {
            let mut only = these.to_vec();
            only.retain(|line| !those.contains(line));
            only.join("\n")
        };
        assert!(
            ours == theirs,
            "aquí:\n{}\n\ncon la biblioteca estándar:\n{}",
            only(&ours, &theirs),
            only(&theirs, &ours)
        );
    }

    /// Lo que se compara son los argumentos y no la línea, que en Windows cambia: este
    /// crate pone comillas también a los que llevan dentro una comilla o un salto de línea,
    /// y la biblioteca estándar no.
    #[test]
    fn recibe_lo_mismo_que_con_la_biblioteca_estandar() {
        const TEST: &str = "tests::recibe_lo_mismo_que_con_la_biblioteca_estandar";
        const ARGS: [&str; 13] = [
            "llano",
            "",
            "con espacio",
            "\tcon\ttabuladores\t",
            "dos\nlíneas",
            r#"di "hola""#,
            r#"di\"hola"#,
            r#"""#,
            r"C:\con espacio\",
            r#"C:\con "comillas\"#,
            r#"\\"\\\""#,
            "%PATH% ^& | < > !",
            "ñandú 🙂",
        ];
        const ENV: [(&str, &str); 8] = [
            (PART_VAR, TEST),
            ("TG_VACIA", ""),
            // Las tres son la misma en Windows, y en los demás sistemas, dos.
            ("Tg_Repetida", "1"),
            ("TG_REPETIDA", "2"),
            ("TG_REPETIDA", "3"),
            // Las hay: `=C:` es en Windows la carpeta actual de esa unidad.
            ("=TG_IGUAL", "a=b"),
            ("TG_RARA", r#"a=b; ñ 🙂 "C:\x y\"#),
            ("ñandú", "1"),
        ];
        if is_part(TEST) {
            return tell();
        }
        let fake = Fake::new([]);
        let folder = odd_folder(&fake);
        let program = std::env::current_exe().unwrap();
        let args = [&part_args(TEST)[..], &ARGS].concat();
        // Con el prefijo que pone Windows a una ruta sin enlaces, y sin él.
        let real = [&program, &folder].map(|path| path.canonicalize().unwrap());
        for [program, cwd] in [real, [program, folder]] {
            let command = CommandSpec::Args {
                program: program.clone(),
                args: args.iter().map(OsString::from).collect(),
            };
            let mut theirs = Command::new(&program);
            theirs.args(&args);
            assert_same(command, &cwd, &ENV, theirs);
        }
    }

    /// Como la que se le da a `cmd`, que no sigue las reglas de comillas habituales.
    #[cfg(windows)]
    #[test]
    fn una_linea_ya_montada_llega_igual_que_con_la_biblioteca_estandar() {
        use std::os::windows::process::CommandExt;
        const TEST: &str = "tests::una_linea_ya_montada_llega_igual_que_con_la_biblioteca_estandar";
        if is_part(TEST) {
            tell();
            return println!("dice: {:?}", own_line());
        }
        let program = std::env::current_exe().unwrap();
        let args = part_args(TEST).join(" ");
        let args = format!(r#"{args} /d  /c "chcp 65001 >nul & "C:\a b\x" "y"" \"#);
        let command = CommandSpec::Line {
            line: format!("\"{}\" {args}", program.display()).into(),
            program: program.clone(),
        };
        let mut theirs = Command::new(&program);
        theirs.raw_arg(&args);
        let cwd = std::env::temp_dir();
        assert_same(command, &cwd, &[(PART_VAR, TEST)], theirs);
    }

    /// Lo que no se dice no es lo de este proceso: con su entrada, un programa que lea
    /// esperaría a que alguien escriba, y lo que escribiera saldría entre lo suyo.
    #[test]
    fn sin_entrada_ni_salidas_no_usa_las_de_este_proceso() {
        const TEST: &str = "tests::sin_entrada_ni_salidas_no_usa_las_de_este_proceso";
        const TEXT: &str = "esto no se ve";
        if is_part(TEST) {
            let orders = [Order::Read(None), Order::Write(TEXT.into()), Order::Exit(5)];
            let fake = Fake::new(orders);
            assert_eq!(wait_exit(&mut fake.spawn()).code(), Some(5));
            // Un guion que no se entiende: lo dice en sus errores.
            fs::write(fake.script.path(), TEXT).unwrap();
            assert!(!wait_exit(&mut fake.spawn()).success());
            return;
        }
        // Esta no se cierra mientras dura el test.
        let (input, _open) = io::pipe().unwrap();
        let output = Command::new(std::env::current_exe().unwrap())
            .args(part_args(TEST))
            .env(PART_VAR, TEST)
            .stdin(input)
            .output()
            .unwrap();
        let stdout = String::from_utf8(output.stdout).unwrap();
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(output.status.success(), "{stdout}\n{stderr}");
        assert!(stdout.contains("1 passed"), "{stdout}");
        assert!(!stdout.contains(TEXT), "{stdout}");
        assert_eq!(stderr, "");
    }

    #[test]
    fn escribe_en_lo_que_se_le_da() {
        let fake = Fake::new([Order::Write("hola".into()), Order::Exit(0)]);
        let file = fake.script.dir().join("salida");
        let mut spec = fake.spec();
        spec.stdout = Some(File::create(&file).unwrap().into());
        assert!(wait_exit(&mut Program::spawn(spec).unwrap()).success());
        assert_eq!(fs::read(&file).unwrap(), b"hola");
        // Y los errores aparte.
        let (from, into) = io::pipe().unwrap();
        fs::write(fake.script.path(), "esto no es una orden").unwrap();
        let mut spec = fake.spec();
        spec.stdout = Some(File::create(&file).unwrap().into());
        spec.stderr = Some(into.into());
        let mut program = Program::spawn(spec).unwrap();
        // Se acaba: este proceso no se queda con ninguna copia.
        assert!(!read_all(from).is_empty());
        assert!(!wait_exit(&mut program).success());
        assert_eq!(fs::read(&file).unwrap(), b"");
    }

    /// Con todo lo que se pueda heredar, uno que tarde en acabar retendría una tubería de
    /// otro, y quien la lee no vería el final.
    #[cfg(windows)]
    #[test]
    fn no_hereda_nada_mas() {
        use std::os::windows::io::AsRawHandle;
        use std::sync::mpsc;
        use windows_sys::Win32::Foundation::{HANDLE_FLAG_INHERIT, SetHandleInformation};
        let (mut from, into) = io::pipe().unwrap();
        // SAFETY: el handle está abierto, y solo cambia si se hereda.
        let inheritable = unsafe {
            SetHandleInformation(
                into.as_raw_handle(),
                HANDLE_FLAG_INHERIT,
                HANDLE_FLAG_INHERIT,
            )
        };
        assert_ne!(inheritable, 0);
        let fake = Fake::new([Order::Pid, Order::Hang]);
        let mut program = fake.spawn();
        fake.wait_pid();
        drop(into);
        let (sender, receiver) = mpsc::channel();
        thread::spawn(move || sender.send(from.read(&mut [0]).unwrap()));
        assert_eq!(receiver.recv_timeout(LIMIT).unwrap(), 0);
        assert_eq!(program.try_wait().unwrap(), None);
    }

    /// La app puede estar ya en un job de Windows que no es suyo: le pasa a lo que lanzan
    /// cargo, cargo-nextest y algunos agentes. El del programa va dentro de ese.
    #[test]
    fn dentro_de_otro_funciona_igual() {
        const TEST: &str = "tests::dentro_de_otro_funciona_igual";
        if is_part(TEST) {
            let fake = Fake::new([Order::Child { detached: false }, Order::Hang]);
            let mut program = fake.spawn();
            let child = Watched::new(fake.wait_child());
            program.kill();
            wait_gone(&child, "el hijo");
            println!("\ndice: sigo aquí");
            return;
        }
        let mut spec = Fake::new([]).spec();
        spec.command = CommandSpec::Args {
            program: std::env::current_exe().unwrap(),
            args: part_args(TEST).map(OsString::from).into(),
        };
        spec.cwd = std::env::temp_dir();
        spec.env.push((PART_VAR.into(), TEST.into()));
        let (from, into) = io::pipe().unwrap();
        spec.stdout = Some(into.into());
        let mut program = Program::spawn(spec).unwrap();
        let output = read_all(from);
        assert!(wait_exit(&mut program).success(), "{output}");
        assert_eq!(told(&output), ["dice: sigo aquí"]);
    }

    /// La app no tiene consola: sin decirle a Windows que el programa va sin ventana, cada
    /// git abriría una. Desde un proceso que sí la tiene no se ve ninguna, pero el programa
    /// entra en la suya, y eso se nota.
    #[cfg(windows)]
    #[test]
    fn no_esta_en_la_consola_de_quien_lo_lanza() {
        use windows_sys::Win32::System::Console::GetConsoleProcessList;
        const TEST: &str = "tests::no_esta_en_la_consola_de_quien_lo_lanza";
        let depth = std::env::var(PART_VAR).ok();
        let depth = depth.map_or(0, |depth| depth.parse().unwrap());
        if depth == 2 {
            let mut pids = [0; 8];
            // SAFETY: `pids` mide lo que se dice.
            let count = unsafe { GetConsoleProcessList(pids.as_mut_ptr(), 8) };
            println!("\ndice: {count} en la consola");
            return;
        }
        // Dos veces, para que quien lo lanza tenga siempre una: la del test puede no estar.
        let mut spec = Fake::new([]).spec();
        spec.command = CommandSpec::Args {
            program: std::env::current_exe().unwrap(),
            args: part_args(TEST).map(OsString::from).into(),
        };
        spec.cwd = std::env::temp_dir();
        spec.env
            .push((PART_VAR.into(), (depth + 1).to_string().into()));
        let (from, into) = io::pipe().unwrap();
        spec.stdout = Some(into.into());
        let mut program = Program::spawn(spec).unwrap();
        let output = read_all(from);
        assert!(wait_exit(&mut program).success(), "{output}");
        if depth == 1 {
            return println!("\n{}", told(&output).join("\n"));
        }
        assert_eq!(told(&output), ["dice: 1 en la consola"]);
    }

    #[test]
    fn uno_que_no_esta_es_no_encontrado() {
        let fake = Fake::new([Order::Exit(0)]);
        let mut spec = fake.spec();
        spec.command = CommandSpec::Args {
            program: fake.script.dir().join("no-esta"),
            args: Vec::new(),
        };
        let error = Program::spawn(spec).err().unwrap();
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
        // Con el número del sistema: `tg-git` mira el de una carpeta que no vale.
        let mut spec = fake.spec();
        spec.cwd = fake.script.dir().join("no-esta");
        let error = Program::spawn(spec).err().unwrap();
        let expected = if cfg!(windows) { 267 } else { 2 };
        assert_eq!(error.raw_os_error(), Some(expected), "{error}");
    }

    #[test]
    fn lo_que_no_se_puede_pedir_no_se_lanza() {
        let fake = Fake::new([Order::Pid]);
        type Change = fn(&mut ProgramSpec);
        let args = |program: &str| CommandSpec::Args {
            program: program.into(),
            args: Vec::new(),
        };
        let relative: Change = |spec| spec.cwd = ".".into();
        let null: Change = |spec| spec.env.push(("A".into(), "secreto\0".into()));
        for change in [relative, null] {
            let mut spec = fake.spec();
            change(&mut spec);
            let error = Program::spawn(spec).err().unwrap();
            assert_eq!(error.kind(), io::ErrorKind::InvalidInput, "{error}");
            assert!(!error.to_string().contains("secreto"), "{error}");
        }
        // Se buscaría en el `PATH` o en la carpeta actual.
        let mut spec = fake.spec();
        spec.command = args("git");
        let error = Program::spawn(spec).err().unwrap();
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput, "{error}");
        assert!(!fake.reports_file().exists());
    }
}
