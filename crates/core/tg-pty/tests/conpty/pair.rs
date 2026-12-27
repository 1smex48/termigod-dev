//! El par: cuál se carga, cuál no y quién es el anfitrión.
//!
//! Se carga una vez por proceso, así que casi todos van en uno aparte.

use std::fs;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::sync::{Arc, Barrier};
use std::thread;

use tg_pty::{ConptySystem, PtySystem};
use tg_testkit::fake_agent::{Order, Report};
use windows_sys::Win32::Foundation::FreeLibrary;
use windows_sys::Win32::System::LibraryLoader::LoadLibraryW;

use crate::support::{Session, in_own_process, pair_dir, processes, spec_of, system};

const DLL: &str = "conpty.dll";
const HOST: &str = "OpenConsole.exe";

/// Copia el par a `dir`, que puede no existir.
fn copy_pair(dir: &Path) {
    fs::create_dir_all(dir).unwrap();
    for file in [DLL, HOST] {
        fs::copy(pair_dir().join(file), dir.join(file)).unwrap();
    }
}

/// El error de cargarlo de `dir`, entero.
fn load_error(dir: &Path) -> String {
    ConptySystem::load(dir).err().unwrap().to_string()
}

#[test]
fn un_par_que_no_es_el_esperado_no_se_carga() {
    in_own_process("pair::un_par_que_no_es_el_esperado_no_se_carga", 0, |dir| {
        let error = load_error(&dir.join("no-esta"));
        assert!(error.contains("falta «") && error.contains(DLL), "{error}");
        assert!(load_error(Path::new("target")).contains("la ruta completa"));

        // Falta uno de los dos.
        for missing in [DLL, HOST] {
            copy_pair(dir);
            fs::remove_file(dir.join(missing)).unwrap();
            let error = load_error(dir);
            assert!(error.contains("falta «"), "{error}");
            assert!(error.contains(missing), "{error}");
        }
        // Uno de los dos es de otra versión, la de Windows, o no lleva
        // ninguna.
        let windows = std::env::var_os("SystemRoot").unwrap();
        let other = Path::new(&windows).join("System32").join("conhost.exe");
        for file in [DLL, HOST] {
            copy_pair(dir);
            fs::copy(&other, dir.join(file)).unwrap();
            let error = load_error(dir);
            assert!(error.contains(file), "{error}");
            assert!(error.contains("tiene que ser la 1.25.2611.9001"), "{error}");

            fs::write(dir.join(file), "nada").unwrap();
            let error = load_error(dir);
            assert!(error.contains(file), "{error}");
            assert!(error.contains("no dice qué versión es"), "{error}");
        }
        // Un fallo no se guarda.
        copy_pair(dir);
        ConptySystem::load(dir).unwrap();
    });
}

#[test]
fn se_carga_uno_por_proceso() {
    in_own_process("pair::se_carga_uno_por_proceso", 0, |dir| {
        system();
        // El mismo, escrito de otra forma.
        let again = pair_dir().join("..").join("CONPTY-1.25.261109001");
        ConptySystem::load(&again).unwrap();
        copy_pair(dir);
        let error = load_error(dir);
        assert!(error.contains("ya tiene cargado el de «"), "{error}");
        system();
    });
}

/// Es lo que pasaría si otra parte del programa cargara una `conpty.dll` por su
/// nombre.
#[test]
fn con_otra_conpty_ya_cargada_es_un_error() {
    in_own_process("pair::con_otra_conpty_ya_cargada_es_un_error", 0, |dir| {
        copy_pair(dir);
        let name: Vec<u16> = dir.join(DLL).as_os_str().encode_wide().chain([0]).collect();
        // SAFETY: el nombre acaba en cero.
        let other = unsafe { LoadLibraryW(name.as_ptr()) };
        assert!(!other.is_null());
        let error = load_error(&pair_dir());
        assert!(error.contains("ya tenía cargada otra"), "{error}");
        // SAFETY: nadie ha usado nada de ella.
        unsafe { FreeLibrary(other) };
        system();
    });
}

#[test]
fn el_anfitrion_es_el_openconsole_empaquetado() {
    let session = Session::start([Order::Pid, Order::Hang]);
    session.wait_report("el aviso", |report| {
        matches!(report, Report::Pid(_)).then_some(())
    });
    // Con `cargo test` puede haber más de uno, y todos tienen que ser él.
    let hosts: Vec<_> = processes()
        .into_iter()
        .filter(|process| process.parent == std::process::id() && process.name == HOST)
        .collect();
    assert!(!hosts.is_empty());
    let expected = pair_dir().join(HOST).canonicalize().unwrap();
    for path in hosts.iter().filter_map(|process| process.path()) {
        assert_eq!(path.canonicalize().unwrap(), expected);
    }
}

/// Sin `OpenConsole.exe` a su lado, `conpty.dll` arranca el `conhost.exe` de
/// Windows, no avisa y se acuerda para siempre. Puede faltar un momento, por
/// ejemplo al actualizar la aplicación.
#[test]
fn sin_su_anfitrion_no_se_abre_y_cuando_vuelve_si() {
    const TEST: &str = "pair::sin_su_anfitrion_no_se_abre_y_cuando_vuelve_si";
    in_own_process(TEST, 0, |dir| {
        copy_pair(dir);
        let system = ConptySystem::load(dir).unwrap();
        let (host, away) = (dir.join(HOST), dir.join("aparte.exe"));
        fs::rename(&host, &away).unwrap();
        let (spec, _file) = spec_of([Order::Exit(4)]);
        let error = system.spawn(spec.clone()).err().unwrap().to_string();
        assert!(error.contains("falta «") && error.contains(HOST), "{error}");
        fs::rename(&away, &host).unwrap();
        let mut pty = system.spawn(spec).unwrap();
        let writer = pty.take_writer().unwrap();
        assert_eq!(Session::read(pty, writer).finish(), Some(4));
    });
}

/// Cargarlo es de todo el proceso, y la app abre varios terminales a la vez al
/// restaurar una ventana.
#[test]
fn se_carga_y_se_abre_desde_varios_hilos_a_la_vez() {
    const TEST: &str = "pair::se_carga_y_se_abre_desde_varios_hilos_a_la_vez";
    in_own_process(TEST, 0, |_| {
        let all = Arc::new(Barrier::new(16));
        let threads: Vec<_> = (0..16)
            .map(|code| {
                let all = Arc::clone(&all);
                thread::spawn(move || {
                    let (spec, _file) = spec_of([Order::Exit(code)]);
                    all.wait();
                    let mut session = Session::open(spec).unwrap();
                    assert_eq!(session.finish(), Some(code.into()));
                })
            })
            .collect();
        for thread in threads {
            thread.join().unwrap();
        }
    });
}
