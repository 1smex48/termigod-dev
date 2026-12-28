//! Una carpeta de usuario vacía, y el entorno con el que un agente no ve ninguna otra: ni una
//! cuenta de aquí, ni una clave, ni nada que diga dónde están.
//!
//! De las variables de aquí pasan solo las de [`KEPT`], y no todas menos unas cuantas: una que no
//! se conozca puede llevar una clave.

use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread;
use std::time::Duration;

use crate::program::{Vars, is_one_of, starts_with};

/// Lo que necesita cualquier programa para arrancar, y nada de quien lo lanza más que cómo se
/// llama su cuenta en el sistema.
const KEPT: &[&str] = if cfg!(windows) {
    &[
        "PATH",
        "PATHEXT",
        "ComSpec",
        "SystemDrive",
        "SystemRoot",
        "windir",
        "TEMP",
        "TMP",
        "ALLUSERSPROFILE",
        "ProgramData",
        "ProgramFiles",
        "ProgramFiles(x86)",
        "ProgramW6432",
        "CommonProgramFiles",
        "CommonProgramFiles(x86)",
        "CommonProgramW6432",
        "PUBLIC",
        "COMPUTERNAME",
        "USERNAME",
        "USERDOMAIN",
        "OS",
        "NUMBER_OF_PROCESSORS",
        "PROCESSOR_ARCHITECTURE",
        "PROCESSOR_IDENTIFIER",
    ]
} else {
    &[
        "PATH", "TMPDIR", "SHELL", "USER", "LOGNAME", "LANG", "LC_ALL", "LC_CTYPE", "TZ",
    ]
};

/// Las de `fake-agent`, que hace de agente en los tests.
const FAKE_AGENT_PREFIX: &str = "TG_FAKE_AGENT_";

/// Las que dicen dónde está la carpeta del usuario, y qué se pone en cada una, visto desde la
/// vacía.
const SYSTEM_FOLDERS: &[(&str, &[&str])] = if cfg!(windows) {
    &[
        ("USERPROFILE", &[]),
        ("APPDATA", &["AppData", "Roaming"]),
        ("LOCALAPPDATA", &["AppData", "Local"]),
    ]
} else {
    &[("HOME", &[])]
};

/// Y las que dicen dónde guarda lo suyo cada agente. Con la de Codex y las de opencode da igual
/// que busquen la carpeta del usuario por otro lado: Codex se la pregunta a Windows. Con la de
/// Claude Code, en macOS, tampoco se mira la entrada del llavero de quien lo lanza
/// (https://code.claude.com/docs/en/authentication.md).
const AGENT_FOLDERS: [(&str, &[&str]); 6] = [
    ("CLAUDE_CONFIG_DIR", &[".claude"]),
    ("CODEX_HOME", &[".codex"]),
    ("XDG_CONFIG_HOME", &[".config"]),
    ("XDG_DATA_HOME", &[".local", "share"]),
    ("XDG_STATE_HOME", &[".local", "state"]),
    ("XDG_CACHE_HOME", &[".cache"]),
];

/// Una carpeta de usuario vacía y otra de trabajo, también vacía, a su lado. Se borran al
/// soltarla, con lo que haya dejado el agente.
pub struct EmptyHome(PathBuf);

impl EmptyHome {
    /// Nueva, en la carpeta temporal del sistema. En Linux y macOS es `/tmp`, y no la de `TMPDIR`:
    /// la de macOS es larga, un agente puede poner un socket en su carpeta, como Codex, y allí la
    /// ruta de uno no puede pasar de 104 bytes.
    pub fn new() -> io::Result<Self> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let process = std::process::id();
        let temp = if cfg!(unix) {
            PathBuf::from("/tmp")
        } else {
            env::temp_dir()
        };
        let home = loop {
            let number = NEXT.fetch_add(1, Ordering::Relaxed);
            let folder = temp.join(format!("tg-sin-cuenta-{process}-{number}"));
            // Una que ya estuviera podría llevar algo.
            match fs::create_dir(&folder) {
                Ok(()) => break Self(folder),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error),
            }
        };
        fs::create_dir(home.work())?;
        for (_, folder) in home.folders() {
            fs::create_dir_all(folder)?;
        }
        Ok(home)
    }

    /// La de trabajo.
    pub fn work(&self) -> PathBuf {
        self.0.join("trabajo")
    }

    fn folders(&self) -> impl Iterator<Item = (&'static str, PathBuf)> {
        let user = self.0.join("usuario");
        let all = SYSTEM_FOLDERS.iter().copied().chain(AGENT_FOLDERS);
        all.map(move |(name, folder)| {
            let mut path = user.clone();
            path.extend(folder);
            (name, path)
        })
    }

    /// De ese entorno, lo que puede ver el agente, con sus carpetas en esta.
    pub fn env(&self, vars: Vars) -> Vars {
        let is_kept = |name: &_| is_one_of(name, KEPT) || starts_with(name, FAKE_AGENT_PREFIX);
        let kept = vars.into_iter().filter(|(name, _)| is_kept(name));
        let folders = self.folders();
        let folders = folders.map(|(name, folder)| (name.into(), folder.into_os_string()));
        kept.chain(folders).collect()
    }
}

/// En Windows no se puede borrar lo que un proceso recién matado tiene todavía abierto: se
/// reintenta durante un segundo. Si ni así, se queda: no lleva nada de nadie.
impl Drop for EmptyHome {
    fn drop(&mut self) {
        let is_gone = |folder: &Path| match fs::remove_dir_all(folder) {
            Err(error) => error.kind() == io::ErrorKind::NotFound,
            Ok(()) => true,
        };
        for _ in 0..40 {
            if is_gone(&self.0) {
                break;
            }
            thread::sleep(Duration::from_millis(25));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solo_pasa_lo_de_la_lista_y_las_carpetas_son_las_vacias() {
        let home = EmptyHome::new().unwrap();
        let ours = home.folders().map(|(name, _)| name);
        let mut given: Vec<&str> = ours.collect();
        given.extend(["PATH", "TG_FAKE_AGENT_SCRIPT"]);
        given.extend(["CI", "ANTHROPIC_API_KEY", "TG_OTRA", "HOMEPATH", "PATHX"]);
        let vars = given.iter().map(|name| ((*name).into(), "SECRETO".into()));

        let env = home.env(vars.collect());

        let (kept, folders) = env.split_at(2);
        let names: Vec<_> = kept
            .iter()
            .map(|(name, _)| name.to_str().unwrap())
            .collect();
        assert_eq!(names, ["PATH", "TG_FAKE_AGENT_SCRIPT"]);
        // Las de las carpetas, una vez cada una, y ninguna es la de fuera.
        assert_eq!(folders.len(), home.folders().count());
        for ((name, value), (expected, folder)) in folders.iter().zip(home.folders()) {
            assert_eq!(
                (name.to_str(), value),
                (Some(expected), &folder.clone().into())
            );
            assert!(folder.starts_with(home.0.join("usuario")), "{expected}");
            assert!(folder.is_dir(), "{expected}");
        }
    }

    #[test]
    fn cada_una_es_nueva_y_se_borra_con_lo_que_lleve() {
        let (one, other) = (EmptyHome::new().unwrap(), EmptyHome::new().unwrap());
        assert_ne!(one.0, other.0);
        assert_eq!(fs::read_dir(one.work()).unwrap().count(), 0);
        fs::write(one.work().join("algo"), "x").unwrap();
        let folder = one.0.clone();
        drop(one);
        assert!(!folder.exists());
        assert!(other.0.is_dir());
    }
}
