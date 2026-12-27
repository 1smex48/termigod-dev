use std::sync::atomic::{AtomicU32, Ordering};

use super::*;

/// Una carpeta temporal, que se borra al soltarla.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("tg-core-shells-{}-{number}", std::process::id());
        let path = std::env::temp_dir().join(name);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    /// Un archivo con ese contenido, que se puede ejecutar.
    fn file(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.0.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, bytes).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        }
        path
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn env(all: &[(&str, &Path)]) -> Env {
    Env::new(all.iter().map(|(k, v)| (k.into(), v.into())).collect())
}

fn names(shells: &[Shell]) -> Vec<&str> {
    shells.iter().map(|shell| shell.name.as_str()).collect()
}

#[test]
fn la_version_sale_del_recurso() {
    let mut bytes = b"MZ relleno VS_VERSION_INFO ".to_vec();
    let text: Vec<u8> = "VS_VERSION_INFO\0"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    // Suelto, sin la firma detrás, no es el recurso.
    bytes.extend(&text);
    bytes.extend([7; 9]);
    assert_eq!(find_version(&bytes), None);
    bytes.extend(&text);
    bytes.extend([0, 0]);
    bytes.extend(0xfeef_04bd_u32.to_le_bytes());
    bytes.extend(0x0001_0000_u32.to_le_bytes());
    // Cortado justo en los números.
    assert_eq!(find_version(&bytes), None);
    bytes.extend(0x0007_0006_u32.to_le_bytes());
    bytes.extend(0x000b_01f4_u32.to_le_bytes());
    assert_eq!(find_version(&bytes).as_deref(), Some("7.6.11.500"));
}

#[cfg(windows)]
#[test]
fn se_encuentran_los_cuatro_de_windows() {
    let root = Folder::new();
    let program = b"MZ";
    let pwsh = root.file(r"Programas\PowerShell\7\pwsh.exe", program);
    let old = r"Windows\System32\WindowsPowerShell\v1.0\powershell.exe";
    let old = root.file(old, program);
    let cmd = root.file(r"Windows\System32\cmd.exe", program);
    root.file(r"Git\cmd\git.exe", program);
    root.file(r"Git\usr\bin\msys-2.0.dll", b"dll");
    let bash = root.file(r"Git\bin\bash.exe", program);
    // El `bash.exe` de WSL y los alias de la tienda, que están vacíos.
    root.file(r"Windows\System32\bash.exe", program);
    root.file(r"WindowsApps\pwsh.exe", b"");
    root.file(r"WindowsApps\bash.exe", b"");
    let folders = ["WindowsApps", r"Windows\System32", r"Git\cmd"];
    let path = std::env::join_paths(folders.map(|folder| root.0.join(folder))).unwrap();
    let env = env(&[
        ("Path", Path::new(&path)),
        ("SystemRoot", &root.0.join("Windows")),
        ("ProgramFiles", &root.0.join("Programas")),
    ]);
    let shells = detect(&env);
    assert_eq!(
        names(&shells),
        ["PowerShell 7", "Windows PowerShell", "cmd", "Git Bash"]
    );
    let programs: Vec<_> = shells.iter().map(|shell| &shell.program).collect();
    assert_eq!(programs, [&pwsh, &old, &cmd, &bash]);
    assert_eq!(shells[3].args, ["--login", "-i"]);
    // Una carpeta de Git a la que le falta algo no es Git Bash, y sin
    // PowerShell 7 el primero es el de Windows.
    fs::remove_file(root.0.join(r"Git\usr\bin\msys-2.0.dll")).unwrap();
    fs::remove_file(&pwsh).unwrap();
    assert_eq!(names(&detect(&env)), ["Windows PowerShell", "cmd"]);
}

/// Uno solo cada vez, en uno de sus sitios y con los demás vacíos.
#[cfg(windows)]
#[test]
fn cada_uno_se_busca_en_todos_sus_sitios() {
    for (name, file) in [
        ("PowerShell 7", r"Suelto\pwsh.exe"),
        ("PowerShell 7", r"Programas\PowerShell\7\pwsh.exe"),
        ("Git Bash", r"Programas\Git\bin\bash.exe"),
        ("Git Bash", r"Local\Programs\Git\bin\bash.exe"),
    ] {
        let root = Folder::new();
        let program = root.file(file, b"MZ");
        if let Some(git) = file.strip_suffix(r"bin\bash.exe") {
            root.file(&format!(r"{git}usr\bin\msys-2.0.dll"), b"dll");
        }
        let shells = detect(&env(&[
            ("PATH", &root.0.join("Suelto")),
            ("ProgramFiles", &root.0.join("Programas")),
            ("LOCALAPPDATA", &root.0.join("Local")),
        ]));
        assert_eq!(names(&shells), [name], "{file}");
        assert_eq!(shells[0].program, program);
    }
}

#[cfg(windows)]
#[test]
fn la_version_de_un_programa_de_verdad() {
    let root = std::env::var_os("SystemRoot").unwrap();
    let version = file_version(&Path::new(&root).join(r"System32\cmd.exe")).unwrap();
    assert!(version.starts_with("10.0."), "{version}");
}

#[cfg(unix)]
#[test]
fn se_encuentran_el_de_la_cuenta_y_sh() {
    let root = Folder::new();
    let account = root.file("zsh", b"#!/bin/sh\n");
    let with = |shell: &Path| detect(&env(&[("SHELL", shell)]));
    let shells = with(&account);
    assert_eq!(names(&shells), ["zsh", "sh"]);
    assert_eq!(shells[0].program, account);
    // Uno que no está, una ruta relativa y el mismo dos veces.
    for shell in ["/no/existe", "zsh", "/bin/sh"] {
        assert_eq!(names(&with(Path::new(shell))), ["sh"]);
    }
    assert_eq!(names(&detect(&env(&[]))), ["sh"]);
}

#[test]
fn se_lanza_el_que_se_pide_el_de_los_ajustes_o_el_primero() {
    let root = Folder::new();
    let file = root.file(if cfg!(windows) { "uno.exe" } else { "uno" }, b"MZ");
    let env = env(&[
        ("PATH", &root.0),
        ("USERPROFILE", &root.0),
        ("HOME", &root.0),
    ]);
    let settings = ShellCommand::new("uno", vec!["-x y".to_owned()]).unwrap();
    let launch = Launch::find(&env, None, Some(&settings), None).unwrap();
    let expected = Launch {
        program: file.clone(),
        args: vec!["-x y".to_owned()],
        cwd: root.0.clone(),
    };
    assert_eq!(launch, expected);
    let full = ShellCommand::new(file.to_str().unwrap(), Vec::new()).unwrap();
    let launch = Launch::find(&env, None, Some(&full), None).unwrap();
    assert_eq!(launch.program, file);
    let asked = Shell::new("otro", root.0.join("otro"), &["a"]);
    let launch = Launch::find(&env, Some(asked), Some(&settings), None).unwrap();
    assert_eq!(
        (launch.program, launch.args),
        (root.0.join("otro"), vec!["a".to_owned()])
    );
    if cfg!(unix) {
        let launch = Launch::find(&env, None, None, None).unwrap();
        assert_eq!(launch.program, Path::new("/bin/sh"));
    } else {
        // No hay ninguno en ese entorno.
        let error = Launch::find(&env, None, None, None).unwrap_err();
        assert_eq!(error, "no se encuentra ningún shell");
    }
}

/// Un alias de la tienda de Windows se ve como un archivo vacío.
#[test]
fn un_alias_de_la_tienda_solo_vale_si_lo_piden_los_ajustes() {
    let root = Folder::new();
    let alias = root.file(if cfg!(windows) { "pwsh.exe" } else { "pwsh" }, b"");
    let env = env(&[
        ("PATH", &root.0),
        ("USERPROFILE", &root.0),
        ("HOME", &root.0),
        ("SHELL", &alias),
    ]);
    let found = detect(&env);
    assert!(
        found.iter().all(|shell| shell.program != alias),
        "{found:?}"
    );
    let settings = ShellCommand::new("pwsh", Vec::new()).unwrap();
    let launch = Launch::find(&env, None, Some(&settings), None).unwrap();
    assert_eq!(launch.program, alias);
}

#[test]
fn lo_que_falta_se_dice() {
    let root = Folder::new();
    let with_path = env(&[
        ("PATH", &root.0),
        ("USERPROFILE", &root.0),
        ("HOME", &root.0),
    ]);
    let find = |env: &Env, program: &str, cwd: Option<PathBuf>| {
        let settings = ShellCommand::new(program, Vec::new()).unwrap();
        Launch::find(env, None, Some(&settings), cwd).unwrap_err()
    };
    assert_eq!(
        find(&with_path, "pwsh", None),
        "el shell de los ajustes, «pwsh», no está en ninguna carpeta del `PATH`"
    );
    assert_eq!(
        find(&with_path, "pwsh -NoLogo", None),
        "el shell de los ajustes, «pwsh -NoLogo», no está en ninguna carpeta del `PATH`; si \
         lleva argumentos, no van con el programa: van en `shell.args`"
    );
    let full = root.0.join("no está").to_str().unwrap().to_owned();
    let error = find(&with_path, &full, None);
    assert!(error.starts_with(&format!("el shell de los ajustes, «{full}», no está; si ")));
    root.file("uno.exe", b"MZ");
    let missing = Some(root.0.join("sin carpeta"));
    let error = find(&with_path, "uno.exe", missing);
    assert!(error.starts_with("no existe la carpeta «"), "{error}");
    let without_home = env(&[("PATH", &root.0)]);
    let error = find(&without_home, "uno.exe", None);
    assert_eq!(error, "no se sabe cuál es la carpeta del usuario");
}
