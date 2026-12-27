//! Los archivos que git ignora y que además nombra un archivo de patrones.
//!
//! Git tiene una orden para eso, `git ls-files --others --ignored --exclude-from`, y **no se
//! usa**: entra en todas las carpetas, también en las ignoradas, y en Windows una unión
//! (`mklink /J`) es para él una carpeta más. Con dos que lleven a la raíz da vueltas, y no
//! acaba en medio minuto *(medido con git 2.55.0)*.
//!
//! Así que git dice qué ignora, sin entrar; aquí se recorre lo que haya dentro, sin pasar por
//! los enlaces; y git dice cuáles de esas rutas cumplen los patrones, sin mirar el disco.

use std::collections::BTreeSet;
use std::ffi::{OsStr, OsString};
use std::fs::{self, FileType};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

use crate::command::Settings;
use crate::run;
use crate::{Error, ErrorKind, Git, Result, parse};

impl Git {
    /// Los archivos de `dir` que git ignora y que además dice `patterns`, un archivo con la
    /// forma de un `.gitignore`.
    ///
    /// Un enlace sale como tal, también una unión de Windows, y no lo que haya al otro lado.
    /// Un repositorio metido ahí dentro, y una carpeta que no se puede leer, salen como una
    /// carpeta.
    pub fn ignored_matching(&self, dir: &Path, patterns: &Path) -> Result<Vec<PathBuf>> {
        let args = [
            "ls-files",
            "-z",
            "--others",
            "--ignored",
            "--exclude-standard",
            "--directory",
        ];
        let ignored: BTreeSet<_> = parse::paths(&self.list(dir, &args)?).into_iter().collect();
        let mut all = Vec::new();
        for path in &ignored {
            // Si todo lo que hay en una carpeta se ignora, salen lo de dentro y ella.
            if path.ancestors().skip(1).any(|path| ignored.contains(path)) {
                continue;
            }
            // Si ha desaparecido mientras tanto, no hay nada que decir.
            if let Ok(data) = fs::symlink_metadata(dir.join(path)) {
                add_all(dir, path, data.file_type(), &mut all);
            }
        }
        if all.is_empty() {
            return Ok(Vec::new());
        }
        let failed = |error: io::Error| {
            let message = format!("no se pudo preguntar a git qué se copia: {error}");
            Error::new(ErrorKind::Failed, message)
        };
        let empty = EmptyRepository::new().map_err(failed)?;
        let args = [
            with_value("--git-dir=", &empty.0),
            with_value("--work-tree=", &empty.0.join("files")),
            "check-ignore".into(),
            "--no-index".into(),
            "--stdin".into(),
            "-z".into(),
        ];
        let settings = Settings::default().and_ignoring(patterns);
        let input = run::input(&all).map_err(failed)?;
        let output = self.launch(dir, &args, &settings, self.list_limits(), Some(input))?;
        // Contesta 1 si no hay ninguno.
        let output = output.success_or_nothing(dir)?.unwrap_or_default();
        let paths = parse::paths(&output).into_iter();
        // Con el `./` que se le ha puesto.
        Ok(paths.map(|path| path.iter().skip(1).collect()).collect())
    }
}

fn with_value(option: &str, value: &Path) -> OsString {
    [OsStr::new(option), value.as_os_str()]
        .into_iter()
        .collect()
}

/// Añade `path` a `all`, o todo lo que tenga dentro si es una carpeta, cada uno acabado en cero.
fn add_all(dir: &Path, path: &Path, kind: FileType, all: &mut Vec<u8>) {
    if kind.is_dir() {
        let entries = fs::read_dir(dir.join(path));
        let entries = entries.and_then(Iterator::collect::<io::Result<Vec<_>>>);
        if let Ok(entries) = entries
            && !entries
                .iter()
                .any(|entry| entry.file_name().eq_ignore_ascii_case(".git"))
        {
            for entry in entries {
                if let Ok(kind) = entry.file_type() {
                    add_all(dir, &path.join(entry.file_name()), kind, all);
                }
            }
            return;
        }
    }
    // Uno que empezara por dos puntos sería para git una orden suya.
    all.extend(b"./");
    all.extend(parse::bytes(path));
    // Los patrones distinguen las carpetas, y git no las va a ver.
    all.extend(kind.is_dir().then_some(b'/'));
    all.push(0);
}

/// Un repositorio sin nada en la carpeta temporal, que se borra al soltarlo. Preguntando desde
/// él no cuenta ningún otro patrón: ni los `.gitignore` ni el `info/exclude` del de verdad.
///
/// Si la app muere justo entonces se queda ahí. No lleva nada del usuario.
struct EmptyRepository(PathBuf);

impl EmptyRepository {
    fn new() -> io::Result<Self> {
        let folder = loop {
            let number = run::NEXT.fetch_add(1, Ordering::Relaxed);
            let name = format!("termigod-git-{}-{number}", std::process::id());
            let folder = std::env::temp_dir().join(name);
            match fs::create_dir(&folder) {
                Ok(()) => break Self(folder),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error),
            }
        };
        // Lo que git mira para creer que lo es.
        for name in ["objects", "refs", "files"] {
            fs::create_dir(folder.0.join(name))?;
        }
        fs::write(folder.0.join("HEAD"), "ref: refs/heads/main\n")?;
        Ok(folder)
    }
}

impl Drop for EmptyRepository {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
