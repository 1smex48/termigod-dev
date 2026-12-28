//! El error de este crate y su `Result`.

use std::fmt;
use std::path::Path;

/// Lo que devuelven las consultas.
pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Una consulta que no se pudo contestar. Su texto es una frase para una persona, sin
/// mayúscula ni punto final.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    kind: ErrorKind,
    message: String,
}

/// Por qué, para quien tenga que hacer algo distinto en cada caso.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ErrorKind {
    /// No hay git, o el único que hay es del propio repositorio.
    NotFound,
    /// Es una versión que no entiende lo que se le pide.
    TooOld,
    /// No existe la carpeta por la que se pregunta.
    NoFolder,
    /// La carpeta no está en ningún repositorio, o es uno sin archivos.
    NotRepository,
    /// Es de otro usuario, y git no se fía.
    NotTrusted,
    /// Otro git está creando un worktree en el mismo repositorio, y ha leído sus datos a medias.
    /// Un momento después ya no pasa.
    HalfMade,
    /// No contestó en el plazo.
    TimedOut,
    /// Contestó más de lo que se admite.
    TooMuchOutput,
    /// Lo ha parado quien lo pidió.
    Stopped,
    /// Esa foto, o ese árbol, ya no está: alguien ha borrado el almacén, o no es suyo.
    NoTree,
    /// Lo demás.
    Failed,
}

impl Error {
    pub(crate) fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }

    /// Git dijo que no. `said` es lo que escribió en su salida de errores, en inglés.
    pub(crate) fn refused(dir: &Path, said: &[u8]) -> Self {
        let said = String::from_utf8_lossy(said);
        let has = |text: &str| said.contains(text);
        let dir = dir.display();
        let (kind, message) = if has("detected dubious ownership") {
            (
                ErrorKind::NotTrusted,
                format!(
                    "git no se fía del repositorio de «{dir}», porque la carpeta es de \
                     otro usuario; si es tuyo, añádelo a `safe.directory` en la \
                     configuración de git"
                ),
            )
        } else if has("not a git repository")
            || has("gitfile does not point to a valid")
            // Un `.git` que no es ni un archivo ni una carpeta, como una tubería.
            || (has("not a regular file: '") && has(".git'"))
        {
            (
                ErrorKind::NotRepository,
                format!("«{dir}» no está en ningún repositorio de git"),
            )
        } else if has("cannot use bare repository") || has("must be run in a work tree") {
            (
                ErrorKind::NotRepository,
                format!("el repositorio de «{dir}» no tiene archivos con los que trabajar"),
            )
        } else if has("failed to read ") && has("/commondir: ") {
            (
                ErrorKind::HalfMade,
                format!("otro git está creando un worktree en el repositorio de «{dir}»"),
            )
        } else if has("from promisor remote") || (has("transport '") && has("' not allowed")) {
            // Lo segundo es todo lo que dice la 2.38: no se deja usar ninguno.
            (
                ErrorKind::Failed,
                "al repositorio le faltan archivos, porque es un clon parcial, y Termigod no \
                 se los pide al remoto; pídeselos antes con git, por ejemplo pasando a esa rama"
                    .to_owned(),
            )
        } else {
            let reason = reason(&said);
            (ErrorKind::Failed, format!("git ha fallado: {reason}"))
        };
        Self::new(kind, message)
    }

    /// Git acabó bien, pero dice que se ha saltado algo. `said` es su salida de errores.
    pub(crate) fn incomplete(said: &[u8]) -> Option<Self> {
        let said = String::from_utf8_lossy(said);
        let line = said.lines().find(|line| is_skipped(line))?;
        let line = shown(line.strip_prefix("warning: ").unwrap_or(line));
        let message = format!("git no ha podido mirarlo todo: {line}");
        Some(Self::new(ErrorKind::Failed, message))
    }

    /// Lo que git dice que se ha saltado, como en [`incomplete`](Self::incomplete), por sus rutas.
    /// `None` si de alguna línea no se saca: un nombre puede llevar un salto.
    pub(crate) fn skipped(said: &[u8]) -> Option<Vec<&[u8]>> {
        let lines = said.split(|&byte| byte == b'\n');
        let lines = lines.map(|line| line.strip_suffix(b"\r").unwrap_or(line));
        let lines = lines.filter(|line| is_skipped(&String::from_utf8_lossy(line)));
        lines.map(skipped_path).collect()
    }

    /// Para git, los archivos de `dir` son los de `root`.
    pub(crate) fn misplaced(dir: &Path, root: &Path) -> Self {
        let (dir, root) = (dir.display(), root.display());
        let message = format!(
            "el repositorio pone los archivos de «{dir}» en «{root}»; quita `core.worktree` de su \
             configuración"
        );
        Self::new(ErrorKind::Failed, message)
    }

    /// El almacén no tiene ese árbol.
    pub(crate) fn no_tree() -> Self {
        Self::new(ErrorKind::NoTree, "esa foto ya no está en su almacén")
    }

    /// Git contestó algo que no tiene la forma que tendría que tener.
    pub(crate) fn unexpected(what: &str) -> Self {
        let message = format!("no se entiende lo que git dice de {what}");
        Self::new(ErrorKind::Failed, message)
    }

    /// Por qué.
    pub fn kind(&self) -> ErrorKind {
        self.kind
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Error {}

/// Por qué no se puede mirar un archivo, como lo dicen Linux, macOS y Git para Windows.
///
/// Está hecha a mano porque git no lo marca de otra forma, y por esa salida hablan también
/// los filtros del usuario, que pueden avisar de cualquier cosa. Un motivo que no esté aquí
/// se escapa.
const REASONS: [&str; 13] = [
    "Permission denied",
    // Lo que contesta macOS con una carpeta que el usuario no ha dejado ver a la app.
    "Operation not permitted",
    "Filename too long",
    "File name too long",
    "Input/output error",
    "I/O error",
    "Too many levels of symbolic links",
    // Un disco de red que se ha ido.
    "Stale file handle",
    "Stale NFS file handle",
    "Transport endpoint is not connected",
    "Host is down",
    "Connection timed out",
    "Operation timed out",
];

/// Si la línea es de una carpeta que git no ha podido abrir, `warning: could not open
/// directory 'a/': MOTIVO`, o de un archivo que sigue y que no ha podido mirar, `a/b:
/// MOTIVO`. En los dos casos se lo salta, y lo que haya cambiado ahí no sale.
///
/// Si lo que no puede leer es un `.gitignore` o un `.gitattributes`, `warning: unable to
/// access`, salen cambios de más, y no de menos.
fn is_skipped(line: &str) -> bool {
    let is_reason = |(_, reason): (&str, &str)| REASONS.contains(&reason);
    line.starts_with("warning: could not open directory ")
        || (!line.starts_with("warning: ") && line.rsplit_once(": ").is_some_and(is_reason))
}

/// La ruta de una de esas líneas, si la lleva entera.
fn skipped_path(line: &[u8]) -> Option<&[u8]> {
    let folder = line.strip_prefix(b"warning: could not open directory '");
    let (line, end): (_, &[u8]) = folder.map_or((line, b": "), |line| (line, b"': "));
    let at = line.windows(end.len()).rposition(|part| part == end)?;
    let path = &line[..at];
    Some(path.strip_suffix(b"/").unwrap_or(path))
}

/// La línea que dice qué pasó, y nada más.
pub(crate) fn reason(said: &str) -> String {
    let lines = || said.lines().map(str::trim).filter(|line| !line.is_empty());
    let cause = |line: &'_ str| {
        let rest = line.strip_prefix("fatal: ");
        rest.or_else(|| line.strip_prefix("error: ")).map(shown)
    };
    lines()
        .find_map(cause)
        .or_else(|| lines().next().map(shown))
        .unwrap_or_else(|| "no dice por qué".to_owned())
}

/// Lo más que se enseña de lo que dice git, en caracteres.
const MAX_SHOWN: usize = 200;

/// Una línea de git, como se enseña. Puede llevar textos del repositorio, así que va sin
/// caracteres de control.
fn shown(line: &str) -> String {
    let mut line = line.chars().filter(|c| !c.is_control());
    let mut shown: String = line.by_ref().take(MAX_SHOWN).collect();
    if line.next().is_some() {
        shown.push('…');
    }
    shown
}

#[cfg(test)]
mod tests {
    use super::*;

    fn refused(said: &str) -> Error {
        Error::refused(Path::new("/a b"), said.as_bytes())
    }

    /// Git tiene una variable para hacer como que las carpetas son de otro.
    #[test]
    fn un_repositorio_de_otro_usuario_se_distingue() {
        let folder = std::env::temp_dir();
        let folder = folder.join(format!("tg-git-ajeno-{}", std::process::id()));
        std::fs::create_dir(&folder).unwrap();
        let empty = folder.join("config");
        std::fs::write(&empty, "").unwrap();
        let git = |args: &[&str]| {
            let mut command = std::process::Command::new("git");
            command.args(args).current_dir(&folder);
            for name in ["GIT_CONFIG_GLOBAL", "GIT_CONFIG_SYSTEM"] {
                command.env(name, &empty);
            }
            for name in ["GIT_DIR", "GIT_WORK_TREE", "GIT_CONFIG_PARAMETERS"] {
                command.env_remove(name);
            }
            command
                .env("GIT_TEST_ASSUME_DIFFERENT_OWNER", "1")
                .env("LC_ALL", "C")
                .env_remove("LANGUAGE")
                .output()
                .unwrap()
        };
        assert!(git(&["init", "-q"]).status.success());
        let said = git(&["status"]).stderr;
        std::fs::remove_dir_all(&folder).unwrap();
        let error = Error::refused(Path::new("/a b"), &said);
        assert_eq!(error.kind(), ErrorKind::NotTrusted, "{error}");
        assert!(error.to_string().contains("«/a b»"), "{error}");
        assert!(error.to_string().contains("`safe.directory`"), "{error}");
    }

    /// Un worktree cuyo repositorio ya no está donde dice su `.git`: los textos de git 2.55.0 y
    /// de la 2.56.1, que lo cambió. Y lo que dicen de un `.git` que es una tubería, leído en su
    /// código (`setup.c`), desde la 2.54: hasta la 2.53 seguían buscando más arriba.
    #[test]
    fn un_worktree_sin_su_repositorio_no_esta_en_ninguno() {
        for said in [
            "fatal: not a git repository: /x/.git/worktrees/w\n",
            "fatal: gitfile does not point to a valid repository: /x/w/.git\n",
            "fatal: not a regular file: '/x/w/.git'\n",
        ] {
            let error = refused(said);
            assert_eq!(error.kind(), ErrorKind::NotRepository, "{said}");
            assert!(error.to_string().contains("«/a b»"), "{error}");
        }
        let error = refused("fatal: not a regular file: 'otro'\n");
        assert_eq!(error.kind(), ErrorKind::Failed);
    }

    /// Los textos de git 2.55.0 con cada una de las dos variables que lo impiden, y el de la
    /// 2.38, que solo entiende la segunda, deducido de su código.
    #[test]
    fn que_faltan_archivos_se_dice_con_cualquier_version() {
        for said in [
            "warning: lazy fetching disabled; some objects may not be available\n\
             fatal: could not fetch e438 from promisor remote\n",
            "fatal: transport 'file' not allowed\n\
             fatal: could not fetch e438 from promisor remote\n",
            "fatal: transport 'ssh' not allowed\nerror: unable to read sha1 file of a.txt (e438)\n",
        ] {
            let error = refused(said).to_string();
            assert!(error.contains("es un clon parcial"), "{error}");
        }
    }

    /// Los textos son los que da git 2.55.0 en Windows, y los de los otros dos sistemas en
    /// los mismos sitios.
    #[test]
    fn lo_que_git_se_salta_se_nota() {
        let incomplete = |said: &str| Error::incomplete(said.as_bytes()).map(|e| e.to_string());
        for (said, expected) in [
            (
                "warning: could not open directory 'a b/': Filename too long\n",
                "could not open directory 'a b/': Filename too long",
            ),
            // El motivo, el que sea.
            (
                "warning: could not open directory 'a/': Algo nuevo\n",
                "could not open directory 'a/': Algo nuevo",
            ),
            (
                "del filtro\na b/c: d.txt: Permission denied\r\notra\n",
                "a b/c: d.txt: Permission denied",
            ),
        ] {
            let expected = format!("git no ha podido mirarlo todo: {expected}");
            assert_eq!(incomplete(said), Some(expected));
        }
        for harmless in [
            "",
            "warning: unable to access 'a/.gitignore': Permission denied\n",
            "warning: These unsafe '.lfsconfig' keys were ignored:\n\n  lfs.x\n",
            "filtro: 3 archivos\n",
            "Permission denied\n",
        ] {
            assert_eq!(incomplete(harmless), None, "{harmless}");
        }
    }

    /// Y de esas líneas se saca la ruta, que en Linux puede no ser UTF-8.
    #[test]
    fn de_lo_que_se_salta_se_sabe_la_ruta() {
        let said = b"warning: could not open directory 'a ': b/': Algo\r\nnada\n\
                     x: y\xff.txt: Permission denied\n";
        let expected = vec![&b"a ': b"[..], b"x: y\xff.txt"];
        assert_eq!(Error::skipped(said), Some(expected));
        // Una carpeta con un salto de línea en el nombre.
        let said = b"warning: could not open directory 'a\nb/': Permission denied\n";
        assert_eq!(Error::skipped(said), None);
    }

    /// Lo que dice git 2.55.0 en Windows si lee los datos de un worktree mientras otro los
    /// escribe. En los demás cambia lo de detrás.
    #[test]
    fn un_worktree_a_medias_se_distingue() {
        let error = refused("fatal: failed to read .git/worktrees/x/commondir: No error\n");
        assert_eq!(error.kind(), ErrorKind::HalfMade);
        let error = refused("fatal: failed to read x: No error\n");
        assert_eq!(error.kind(), ErrorKind::Failed);
    }

    #[test]
    fn de_lo_demas_se_ensena_una_linea() {
        let cases = [
            ("fatal: bad object HEAD\n", "bad object HEAD"),
            ("warning: x\n\nerror: y\nfatal: z\n", "y"),
            ("\n  otra cosa  \nmás\n", "otra cosa"),
            ("", "no dice por qué"),
            // Lo que un terminal tomaría por una orden.
            ("fatal: a\x1b[2J\x07b\u{9b}c\n", "a[2Jbc"),
        ];
        for (said, expected) in cases {
            let error = refused(said);
            assert_eq!(error.kind(), ErrorKind::Failed);
            assert_eq!(error.to_string(), format!("git ha fallado: {expected}"));
        }
        let long = refused(&format!("fatal: {}\n", "ñ".repeat(5_000))).to_string();
        assert_eq!(long, format!("git ha fallado: {}…", "ñ".repeat(200)));
        let exact = refused(&format!("fatal: {}\n", "ñ".repeat(200))).to_string();
        assert!(exact.ends_with('ñ'), "{exact}");
    }
}
