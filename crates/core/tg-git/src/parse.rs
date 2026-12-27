//! Entender lo que contesta git, en sus formatos para máquinas.
//!
//! Todo son bytes: los nombres de los archivos y de las ramas los elige cualquiera. Lo
//! que no tenga la forma que dice la documentación es un error, y no un cambio que se
//! calla.

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::path::PathBuf;

use crate::{
    Branch, Change, ChangeKind, Distance, Error, ErrorKind, Head, LOCAL, Result, Special,
    SpecialKind, Worktree,
};

/// La primera versión que lo entiende todo: `safe.bareRepository` es de ella. `git worktree
/// list` tiene `-z` desde la 2.36.
const MINIMUM: (u32, u32) = (2, 38);

/// `git version 2.55.0.windows.5`
pub(crate) fn check_version(output: &[u8]) -> Result<()> {
    let text = String::from_utf8_lossy(output);
    let version = text.lines().next().unwrap_or_default();
    let version = version.strip_prefix("git version ").unwrap_or_default();
    let mut numbers = version.split('.').map(str::parse);
    let (Some(Ok(major)), Some(Ok(minor))) = (numbers.next(), numbers.next()) else {
        let message = "el git del `PATH` no dice qué versión es";
        return Err(Error::new(ErrorKind::Failed, message));
    };
    if (major, minor) < MINIMUM {
        let (major, minor) = MINIMUM;
        let message = format!(
            "git {version} es demasiado antiguo: hace falta el {major}.{minor} o uno posterior"
        );
        return Err(Error::new(ErrorKind::TooOld, message));
    }
    Ok(())
}

/// Una sola línea, sin su salto final. Puede tener más dentro.
fn line(output: &[u8]) -> &[u8] {
    output.strip_suffix(b"\n").unwrap_or(output)
}

/// `/ruta\n`
pub(crate) fn root(output: &[u8]) -> Result<PathBuf> {
    let root = path(line(output));
    if root.as_os_str().is_empty() {
        return Err(Error::unexpected("la raíz del repositorio"));
    }
    Ok(root)
}

/// `refs/heads/main\n`
pub(crate) fn branch(output: &[u8]) -> String {
    let name = text(line(output));
    name.strip_prefix(LOCAL).map(str::to_owned).unwrap_or(name)
}

/// `5701a05dc29f7efdfd7de3f0309f13bb913644c7\n`. En un repositorio con SHA-256 es más
/// largo.
pub(crate) fn commit(output: &[u8]) -> Result<String> {
    let id = line(output);
    if id.len() < 40 || !id.iter().all(u8::is_ascii_hexdigit) {
        return Err(Error::unexpected("un commit"));
    }
    Ok(text(id))
}

/// `2\t1\n`
pub(crate) fn distance(output: &[u8]) -> Result<Distance> {
    let output = text(line(output));
    let numbers = output.split_once('\t');
    let numbers = numbers.and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?)));
    let (ahead, behind) = numbers.ok_or_else(|| Error::unexpected("cuánto adelanta la rama"))?;
    Ok(Distance { ahead, behind })
}

/// Los programas que hay en la configuración, por su nombre.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Programs {
    /// Los filtros que pone el repositorio, también si el usuario tiene otro que se llame
    /// igual.
    pub(crate) of_repository: BTreeSet<OsString>,
    /// Los filtros del usuario y los del sistema.
    pub(crate) of_user: BTreeSet<OsString>,
    /// Si el repositorio le dice a Git LFS qué programas ejecutar.
    pub(crate) has_extensions: bool,
    /// Los ganchos, sean de quien sean.
    pub(crate) hooks: BTreeSet<OsString>,
    /// Si alguno es para cuando se sacan los archivos.
    pub(crate) has_checkout_hook: bool,
}

/// Lo que pide [`PROGRAMS`](crate::command::PROGRAMS).
///
/// Cada uno son dos trozos acabados en cero: de dónde sale, `local` o `global`, y la
/// clave con su valor, `filter.NOMBRE.clean\nVALOR`. El nombre puede llevar puntos.
pub(crate) fn programs(output: &[u8]) -> Result<Programs> {
    let mut programs = Programs::default();
    for (is_user, entry) in scoped(output)? {
        let mut parts = entry.splitn(2, |&byte| byte == b'\n');
        let key = parts.next().unwrap_or_default();
        if key.starts_with(b"lfs.") {
            programs.has_extensions |= !is_user;
            continue;
        }
        let hook = key.strip_prefix(b"hook.");
        let name = hook
            .or_else(|| key.strip_prefix(b"filter."))
            .and_then(|key| Some(&key[..key.iter().rposition(|&byte| byte == b'.')?]))
            .and_then(os_string)
            .ok_or_else(|| Error::unexpected("los programas del repositorio"))?;
        let names = if hook.is_some() {
            programs.has_checkout_hook |= parts.next() == Some(b"post-checkout");
            &mut programs.hooks
        } else if is_user {
            &mut programs.of_user
        } else {
            &mut programs.of_repository
        };
        names.insert(name);
    }
    Ok(programs)
}

/// Si alguna de esas claves la pone el repositorio.
pub(crate) fn is_any_of_repository(output: &[u8]) -> Result<bool> {
    Ok(scoped(output)?.iter().any(|(is_user, _)| !is_user))
}

/// Lo que dice `git config --show-scope -z`: cada clave, y si es del usuario o del sistema.
fn scoped(output: &[u8]) -> Result<Vec<(bool, &[u8])>> {
    let mut all = Vec::new();
    let mut parts = zero_ended(output);
    while let Some(scope) = parts.next() {
        let entry = parts.next();
        let entry = entry.ok_or_else(|| Error::unexpected("la configuración"))?;
        all.push((matches!(scope, b"global" | b"system"), entry));
    }
    Ok(all)
}

/// El formato `--porcelain=v2 -z`: cada archivo acaba en cero, y la clase es la primera
/// letra. Delante de la ruta va un número fijo de campos, separados por un espacio.
pub(crate) fn changes(output: &[u8]) -> Result<Vec<Change>> {
    let mut changes = Vec::new();
    for entry in zero_ended(output) {
        let (kind, fields) = match entry.first() {
            // De la rama o de lo guardado aparte.
            Some(b'#') => continue,
            Some(b'1') => (ChangeKind::Tracked, 8),
            Some(b'u') => (ChangeKind::Conflicted, 10),
            Some(b'?') => (ChangeKind::Untracked, 1),
            Some(b'!') => (ChangeKind::Ignored, 1),
            _ => return Err(Error::unexpected("los cambios")),
        };
        let file = entry.splitn(fields + 1, |&byte| byte == b' ').nth(fields);
        let file = file.filter(|file| !file.is_empty());
        changes.push(Change {
            path: path(file.ok_or_else(|| Error::unexpected("los cambios"))?),
            kind,
        });
    }
    Ok(changes)
}

/// Lo que da `git ls-files -v --stage -z`: `H 100644 COMMIT 0\tRUTA`. La letra es minúscula
/// con `assume-unchanged`, y una `S` con `skip-worktree`.
pub(crate) fn specials(output: &[u8]) -> Result<Vec<Special>> {
    let mut all = Vec::new();
    for entry in zero_ended(output) {
        let wrong = || Error::unexpected("el índice");
        let tab = entry.iter().position(|&byte| byte == b'\t');
        let (fields, file) = entry.split_at(tab.ok_or_else(wrong)?);
        let [tag, b' ', mode @ ..] = fields else {
            return Err(wrong());
        };
        let kind = if mode.starts_with(b"160000 ") {
            SpecialKind::Submodule
        } else if tag.is_ascii_lowercase() || *tag == b'S' {
            SpecialKind::Unwatched
        } else if mode.starts_with(b"120000 ") {
            SpecialKind::Link
        } else {
            continue;
        };
        all.push(Special {
            path: path(&file[1..]),
            kind,
        });
    }
    Ok(all)
}

/// Rutas acabadas en cero. La de una carpeta puede llevar una barra al final.
pub(crate) fn paths(output: &[u8]) -> Vec<PathBuf> {
    zero_ended(output).map(path).collect()
}

/// Cada worktree son varias líneas acabadas en cero, con otro cero detrás de la última.
pub(crate) fn worktrees(output: &[u8]) -> Result<Vec<Worktree>> {
    let mut all: Vec<Worktree> = Vec::new();
    for line in zero_ended(output) {
        let mut parts = line.splitn(2, |&byte| byte == b' ');
        let name = parts.next().unwrap_or_default();
        let value = parts.next().unwrap_or_default();
        if name == b"worktree" {
            all.push(Worktree {
                path: path(value),
                head: Head::default(),
                is_main: all.is_empty(),
                is_bare: false,
                locked: None,
                prunable: None,
            });
            continue;
        }
        let Some(last) = all.last_mut() else {
            return Err(Error::unexpected("los worktrees"));
        };
        match name {
            // Todo ceros es que no hay ningún commit.
            b"HEAD" if value.iter().all(|&byte| byte == b'0') => {}
            b"HEAD" => last.head.commit = Some(commit(value)?),
            b"branch" => last.head.branch = Some(branch(value)),
            b"bare" => last.is_bare = true,
            b"locked" => last.locked = Some(text(value)),
            b"prunable" => last.prunable = Some(text(value)),
            // `detached`, la del final, en blanco, y las que añada otra versión.
            _ => {}
        }
    }
    Ok(all)
}

/// Lo que pide [`BRANCH_FORMAT`](crate::command::BRANCH_FORMAT), una por línea.
pub(crate) fn branches(output: &[u8]) -> Result<Vec<Branch>> {
    let mut branches = Vec::new();
    for line in output.split_inclusive(|&byte| byte == b'\n').map(line) {
        let fields: Vec<_> = line.split(|&byte| byte == 0).collect();
        let [name, id, upstream, target] = fields[..] else {
            return Err(Error::unexpected("las ramas"));
        };
        // Otro nombre de una que ya sale, como `origin/HEAD`.
        if !target.is_empty() {
            continue;
        }
        branches.push(Branch {
            full_name: text(name),
            commit: commit(id)?,
            upstream: (!upstream.is_empty()).then(|| text(upstream)),
        });
    }
    Ok(branches)
}

/// Los trozos de un texto en el que cada uno acaba en cero.
fn zero_ended(output: &[u8]) -> impl Iterator<Item = &[u8]> {
    let parts = output.split_inclusive(|&byte| byte == 0);
    parts.map(|part| part.strip_suffix(&[0]).unwrap_or(part))
}

/// Para enseñarlo.
fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// Una ruta, como la escribe el sistema.
#[cfg(unix)]
pub(crate) fn path(bytes: &[u8]) -> PathBuf {
    os_string(bytes).unwrap_or_default().into()
}

/// Una ruta, como la escribe el sistema: git usa `/` también en Windows, y siempre UTF-8.
#[cfg(windows)]
pub(crate) fn path(bytes: &[u8]) -> PathBuf {
    std::path::Path::new(&text(bytes)).components().collect()
}

/// Una ruta, como la escribe git.
#[cfg(unix)]
pub(crate) fn bytes(path: &std::path::Path) -> Vec<u8> {
    std::os::unix::ffi::OsStrExt::as_bytes(path.as_os_str()).to_vec()
}

/// Una ruta, como la escribe git.
#[cfg(windows)]
pub(crate) fn bytes(path: &std::path::Path) -> Vec<u8> {
    path.to_string_lossy().replace('\\', "/").into_bytes()
}

/// Los mismos bytes, si se le pueden dar a un programa.
#[cfg(unix)]
fn os_string(bytes: &[u8]) -> Option<OsString> {
    Some(std::os::unix::ffi::OsStringExt::from_vec(bytes.to_vec()))
}

/// Los mismos bytes, si se le pueden dar a un programa.
#[cfg(windows)]
fn os_string(bytes: &[u8]) -> Option<OsString> {
    str::from_utf8(bytes).ok().map(OsString::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "5701a05dc29f7efdfd7de3f0309f13bb913644c7";

    /// Git no sabe escribir estos nombres en Windows, pero un repositorio hecho en otro
    /// sistema los trae, y salen en sus cambios.
    #[test]
    fn un_nombre_puede_llevar_cualquier_byte() {
        let output = format!("1 .M N... 100644 100644 100644 {ID} {ID} a  1 b\nc\0? d \0");
        let mut output = output.into_bytes();
        output.extend(b"? caf\xe9\0");
        let paths: Vec<_> = changes(&output)
            .unwrap()
            .into_iter()
            .map(|change| change.path)
            .collect();
        assert_eq!(paths[..2], ["a  1 b\nc", "d "].map(PathBuf::from));
        assert_eq!(paths[2].to_string_lossy(), "caf\u{fffd}");
        assert_eq!(paths.len(), 3);
    }

    /// Una lista a medias diría que hay menos cambios de los que hay.
    #[test]
    fn lo_que_no_tiene_su_forma_es_un_error() {
        let kind = |error: Error| error.kind();
        for wrong in ["x a\0", "1 .M N... a.txt\0", "\0", "? \0", "2 R. x\0"] {
            let error = changes(wrong.as_bytes()).unwrap_err();
            assert_eq!(error.kind(), ErrorKind::Failed, "{wrong:?}");
        }
        for wrong in ["", "HEAD\n", &ID[1..], &format!("{ID} ")] {
            assert_eq!(
                commit(wrong.as_bytes()).map_err(kind),
                Err(ErrorKind::Failed)
            );
        }
        for wrong in ["", "1", "1 2\n", "a\t1\n", "-1\t1\n"] {
            assert_eq!(
                distance(wrong.as_bytes()).map_err(kind),
                Err(ErrorKind::Failed)
            );
        }
        for wrong in ["refs/heads/a\0\n", "\n"] {
            assert_eq!(
                branches(wrong.as_bytes()).map_err(kind),
                Err(ErrorKind::Failed)
            );
        }
        for wrong in ["local\0", "local\0x\n1\0", "local\0filter.\n1\0"] {
            assert_eq!(
                programs(wrong.as_bytes()).map_err(kind),
                Err(ErrorKind::Failed)
            );
        }
        assert_eq!(root(b"\n").map_err(kind), Err(ErrorKind::Failed));
        assert_eq!(worktrees(b"HEAD x\0").map_err(kind), Err(ErrorKind::Failed));
    }

    #[test]
    fn de_los_filtros_se_sabe_de_quien_son() {
        let output = "system\0filter.lfs.clean\nx\0global\0filter.mío.process\nx\0\
                      global\0lfs.extension.mía.clean\nx\0\
                      local\0filter.a.b=c.clean\nx\ny\0worktree\0filter.d.process\0\
                      command\0filter.e.clean\nx\0local\0filter.lfs.clean\nz\0\
                      global\0hook.a.b.command\nx\0local\0hook.c.event\npost-checkout\0";
        let found = programs(output.as_bytes()).unwrap();
        let names = |names: &[&str]| names.iter().map(OsString::from).collect();
        let expected = Programs {
            of_repository: names(&["a.b=c", "d", "e", "lfs"]),
            of_user: names(&["lfs", "mío"]),
            has_extensions: false,
            hooks: names(&["a.b", "c"]),
            has_checkout_hook: true,
        };
        assert_eq!(found, expected);
        assert_eq!(programs(b"").unwrap(), Programs::default());
        let other = programs(b"local\0hook.c.event\npre-commit\0").unwrap();
        assert!(!other.has_checkout_hook);
        for scope in ["local", "worktree"] {
            let output = format!("{scope}\0lfs.Extension.x.clean\ny\0");
            assert!(programs(output.as_bytes()).unwrap().has_extensions);
        }
    }

    #[test]
    fn una_clave_es_del_repositorio_si_no_es_del_usuario() {
        let is_any = |output: &str| is_any_of_repository(output.as_bytes()).unwrap();
        assert!(!is_any(""));
        assert!(!is_any("global\0a.b\0system\0c.d\0"));
        assert!(is_any("global\0a.b\0local\0c.d\0"));
        assert!(is_any_of_repository(b"local\0").is_err());
    }

    #[test]
    fn del_indice_sale_solo_lo_que_esconde_algo() {
        let entry = |start: &str, file: &str| format!("{start} {ID} 0\t{file}\0");
        let output = [
            entry("H 100644", "normal"),
            entry("h 100644", "a b\tc"),
            entry("S 100755", "aparte"),
            entry("s 160000", "los dos"),
            entry("H 160000", "sub"),
            entry("H 120000", "enlace"),
            entry("M 100644", "en conflicto"),
        ];
        let found = specials(output.concat().as_bytes()).unwrap();
        let found: Vec<_> = found
            .iter()
            .map(|s| (s.path.to_str().unwrap(), s.kind))
            .collect();
        let expected = [
            ("a b\tc", SpecialKind::Unwatched),
            ("aparte", SpecialKind::Unwatched),
            ("los dos", SpecialKind::Submodule),
            ("sub", SpecialKind::Submodule),
            ("enlace", SpecialKind::Link),
        ];
        assert_eq!(found, expected);
        for wrong in ["\0", "H 100644\0", "\tx\0", "Hx\ty\0"] {
            let error = specials(wrong.as_bytes()).unwrap_err();
            assert_eq!(error.kind(), ErrorKind::Failed, "{wrong:?}");
        }
    }

    /// Con SHA-256, los identificadores tienen 64 cifras.
    #[test]
    fn un_commit_puede_ser_largo() {
        let long = "ab".repeat(32);
        assert_eq!(commit(format!("{long}\n").as_bytes()).unwrap(), long);
    }

    #[test]
    fn lo_que_no_se_conoce_de_un_worktree_no_estorba() {
        let output = format!("worktree /a\0HEAD {ID}\0detached\0nuevo x\0locked\0\0");
        let all = worktrees(output.as_bytes()).unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].head.commit.as_deref(), Some(ID));
        assert_eq!(all[0].locked.as_deref(), Some(""));
        assert_eq!(all[0].prunable, None);
    }
}
