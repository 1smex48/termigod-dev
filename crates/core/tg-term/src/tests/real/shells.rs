//! `fake-agent`, lanzado a mano desde los shells de este sistema: interactivos,
//! tecleando lo que teclearía alguien.
//!
//! **Ninguno lee ni cambia nada de quien ejecuta los tests**: ni su
//! configuración, ni su historial, ni sus cachés.

use tg_testkit::fake_agent::{self, Order, Report, Script};

use super::Session;
use crate::{OpenSpec, ProgramExit};

const PROMPT: &str = "listo>";

/// Abre el shell, lanza `fake-agent` con `launch`, habla con él y sale. `prepare`
/// da lo que hay que lanzar, y recibe una carpeta vacía que hace de la personal.
fn check(launch: &str, prepare: impl FnOnce(&std::path::Path) -> OpenSpec) {
    let folder = Script::from([
        Order::Raw,
        Order::Write("dentro".into()),
        Order::Read(Some(b"q".to_vec())),
        Order::Exit(5),
    ])
    .save_temp()
    .unwrap();
    let spec = prepare(folder.dir());
    let mut session = Session::open(super::new_host(), folder, spec);
    let prompt = |session: &mut Session, count: usize| {
        session.viewer.until("el prompt", |viewer| {
            let rows = viewer.rows();
            rows.iter().filter(|row| row.starts_with(PROMPT)).count() == count
        });
    };
    prompt(&mut session, 1);
    session.type_text(&format!("{launch}\n"));
    session.viewer.until_text("dentro");
    session.type_text("holaq");
    session.report("lo tecleado", |report| {
        (*report == Report::MarkerSeen).then_some(())
    });
    prompt(&mut session, 2);
    session.type_text("exit 3\n");
    assert_eq!(session.viewer.until_exit(), ProgramExit::Code(3));
    session.close();
    session.viewer.until_ended();
    let received: Vec<u8> = session
        .reports()
        .into_iter()
        .filter_map(|report| match report {
            Report::Received(bytes) => Some(bytes),
            _ => None,
        })
        .flatten()
        .collect();
    assert_eq!(String::from_utf8(received).unwrap(), "holaq");
}

#[cfg(unix)]
#[test]
fn desde_el_shell_del_sistema() {
    check(r#""$AGENTE" guion.txt"#, |home| {
        let mut spec = super::spec_of("/bin/sh", &["-i"]);
        // Ninguna variable de fuera.
        spec.spawn.env = [
            ("HOME", home.to_str().unwrap()),
            ("HISTFILE", ""),
            ("PATH", "/usr/bin:/bin"),
            ("PS1", "listo> "),
            ("TERM", "xterm-256color"),
            ("AGENTE", fake_agent::path().unwrap().to_str().unwrap()),
        ]
        .map(|(name, value)| (name.into(), value.into()))
        .into();
        spec
    });
}

#[cfg(windows)]
mod windows {
    use std::path::{Path, PathBuf};

    use super::super::{set_env, spec_of, system_program};
    use super::*;

    /// Un shell, con la carpeta personal en `home`.
    fn shell(program: &Path, args: &[&str], home: &Path) -> OpenSpec {
        let mut spec = spec_of(program, args);
        // De aquí sacan los dos PowerShell dónde están su perfil, su historial y
        // sus cachés, y Git Bash, dónde está lo suyo.
        for name in ["USERPROFILE", "HOME"] {
            set_env(&mut spec, name, home);
        }
        set_env(&mut spec, "APPDATA", home.join("AppData/Roaming"));
        set_env(&mut spec, "LOCALAPPDATA", home.join("AppData/Local"));
        set_env(&mut spec, "AGENTE", fake_agent::path().unwrap());
        spec
    }

    fn power_shell(program: &Path) {
        // `PSReadLine` se carga con el primer prompt.
        const START: &str = "Set-PSReadLineOption -HistorySaveStyle SaveNothing; \
                             function prompt { 'listo> ' }";
        check("& $env:AGENTE guion.txt", |home| {
            let args = ["-NoLogo", "-NoProfile", "-NoExit", "-Command", START];
            let mut spec = shell(program, &args, home);
            let cache = home.join("modulos");
            set_env(&mut spec, "PSModuleAnalysisCachePath", cache);
            // Ni avisa a nadie ni mira en la red si hay otra versión.
            set_env(&mut spec, "POWERSHELL_TELEMETRY_OPTOUT", "1");
            set_env(&mut spec, "POWERSHELL_UPDATECHECK", "Off");
            spec
        });
    }

    /// El primero de `candidates` que existe. Si no hay ninguno, lo dice.
    fn installed(name: &str, candidates: impl IntoIterator<Item = PathBuf>) -> Option<PathBuf> {
        let found = candidates.into_iter().find(|path| path.is_file());
        if found.is_none() {
            eprintln!("{name} no está instalado: no se prueba");
        }
        found
    }

    #[test]
    fn desde_pwsh() {
        let path = std::env::var_os("PATH").unwrap();
        let folders = std::env::split_paths(&path).map(|folder| folder.join("pwsh.exe"));
        if let Some(program) = installed("pwsh", folders) {
            power_shell(&program);
        }
    }

    #[test]
    fn desde_windows_powershell() {
        let path = system_program("WindowsPowerShell/v1.0/powershell.exe");
        if let Some(program) = installed("Windows PowerShell", [path]) {
            power_shell(&program);
        }
    }

    #[test]
    fn desde_cmd() {
        check(r#""%AGENTE%" guion.txt"#, |home| {
            // `/d` es sin las órdenes de arranque que tenga puestas el usuario.
            let mut spec = shell(&system_program("cmd.exe"), &["/d", "/k"], home);
            set_env(&mut spec, "PROMPT", "listo$G$S");
            spec
        });
    }

    #[test]
    fn desde_git_bash() {
        let folders = ["ProgramFiles", "LOCALAPPDATA"]
            .into_iter()
            .filter_map(std::env::var_os)
            .flat_map(|folder| {
                ["Git/bin/bash.exe", "Programs/Git/bin/bash.exe"]
                    .map(|path| Path::new(&folder).join(path))
            });
        if let Some(program) = installed("Git Bash", folders) {
            check(r#""$AGENTE" guion.txt"#, |home| {
                let args = ["--noprofile", "--norc", "-i"];
                let mut spec = shell(&program, &args, home);
                set_env(&mut spec, "HISTFILE", "");
                set_env(&mut spec, "PS1", "listo> ");
                spec
            });
        }
    }
}
