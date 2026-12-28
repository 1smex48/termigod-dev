//! Entender lo que contesta git, en sus formatos para máquinas.
//!
//! Todo son bytes: los nombres de los archivos y de las ramas los elige cualquiera. Lo
//! que no tenga la forma que dice la documentación es un error, y no un cambio que se
//! calla.

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::path::PathBuf;

use crate::{
    Branch, Change, ChangeKind, Difference, DifferenceKind, Distance, Error, ErrorKind, Head,
    LOCAL, Result, Special, SpecialKind, Worktree,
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
    /// De qué commit o de qué árbol salen los atributos, si no es de la carpeta. No es un programa,
    /// pero así no hace falta otro git para saberlo.
    pub(crate) attributes: Option<String>,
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
        if key == b"attr.tree" {
            // Cuenta el último.
            programs.attributes = parts.next().map(text);
            continue;
        }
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

/// Un archivo del índice.
pub(crate) struct Entry<'a> {
    /// La marca que le pone git: minúscula con `assume-unchanged`, y una `S` con
    /// `skip-worktree`.
    tag: u8,
    mode: &'a [u8],
    /// El objeto que tiene lo que lleva dentro.
    pub(crate) id: &'a [u8],
    /// La ruta, como la escribe git.
    pub(crate) path: &'a [u8],
}

impl Entry<'_> {
    /// El nombre, sin su carpeta.
    pub(crate) fn name(&self) -> &[u8] {
        let slash = self.path.iter().rposition(|&byte| byte == b'/');
        &self.path[slash.map_or(0, |at| at + 1)..]
    }

    pub(crate) fn is_submodule(&self) -> bool {
        self.mode == SUBMODULE
    }

    /// Si es una carpeta entera, que en un índice disperso es una sola línea.
    pub(crate) fn is_folder(&self) -> bool {
        self.mode == b"040000"
    }

    /// Si git tiene orden de no mirarlo en la carpeta.
    pub(crate) fn is_unwatched(&self) -> bool {
        self.tag.is_ascii_lowercase() || self.is_sparse()
    }

    /// Si puede no estar en la carpeta, porque alguien ha pedido que no esté.
    pub(crate) fn is_sparse(&self) -> bool {
        self.tag.eq_ignore_ascii_case(&b'S')
    }
}

/// Los permisos que le pone git a un submódulo.
const SUBMODULE: &[u8] = b"160000";

/// Lo que da `git ls-files -v --stage -z`: `H 100644 OBJETO 0\tRUTA`.
pub(crate) fn entries(output: &[u8]) -> Result<Vec<Entry<'_>>> {
    let entry = |line| entry(line).ok_or_else(|| Error::unexpected("el índice"));
    zero_ended(output).map(entry).collect()
}

fn entry(line: &[u8]) -> Option<Entry<'_>> {
    let tab = line.iter().position(|&byte| byte == b'\t')?;
    let mut fields = line[..tab].split(|&byte| byte == b' ');
    let &[tag] = fields.next()? else { return None };
    Some(Entry {
        tag,
        mode: fields.next()?,
        id: fields.next()?,
        path: &line[tab + 1..],
    })
}

/// Lo que da `git ls-files -v --stage -z`, solo lo que no es como lo demás.
pub(crate) fn specials(output: &[u8]) -> Result<Vec<Special>> {
    let special = |entry: Entry<'_>| {
        let kind = if entry.is_submodule() {
            SpecialKind::Submodule
        } else if entry.is_unwatched() {
            SpecialKind::Unwatched
        } else if entry.mode == b"120000" {
            SpecialKind::Link
        } else {
            return None;
        };
        let path = path(entry.path);
        Some(Special { path, kind })
    };
    Ok(entries(output)?.into_iter().filter_map(special).collect())
}

/// Lo que hay en la carpeta y no está igual en el índice.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Dirty<'a> {
    /// El último commit, si hay alguno.
    pub(crate) commit: Option<&'a [u8]>,
    pub(crate) files: Vec<DirtyFile<'a>>,
}

/// Uno de esos archivos.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct DirtyFile<'a> {
    /// La ruta, como la escribe git. La de una carpeta con su propio repositorio acaba en `/`.
    pub(crate) path: &'a [u8],
    /// Lo que tiene git de él, permisos y objeto. En un conflicto, lo de aquí. `None` si es nuevo,
    /// o si aquí estaba borrado.
    pub(crate) kept: Option<(&'a [u8], &'a [u8])>,
    /// Si lo que hay ahora es una carpeta con su propio repositorio, y no un submódulo.
    pub(crate) is_repository: bool,
    pub(crate) is_conflicted: bool,
}

impl DirtyFile<'_> {
    /// Si para git es un submódulo.
    pub(crate) fn is_submodule(&self) -> bool {
        self.kept.is_some_and(|(mode, _)| mode == SUBMODULE)
    }

    /// La ruta, sin la barra que le pone git a la de un repositorio.
    pub(crate) fn name(&self) -> &[u8] {
        self.path.strip_suffix(b"/").unwrap_or(self.path)
    }
}

/// El formato `--porcelain=v2 -z --branch`, sin lo que solo está preparado para el commit.
pub(crate) fn dirty(output: &[u8]) -> Result<Dirty<'_>> {
    let mut dirty = Dirty::default();
    for entry in zero_ended(output) {
        let wrong = || Error::unexpected("los cambios");
        if let Some(header) = entry.strip_prefix(b"# ") {
            let commit = header.strip_prefix(b"branch.oid ");
            // En uno sin commits dice `(initial)`.
            dirty.commit = commit
                .filter(|id| id.iter().all(u8::is_ascii_hexdigit))
                .or(dirty.commit);
            continue;
        }
        let count = match entry.first() {
            Some(b'1') => 8,
            Some(b'u') => 10,
            Some(b'?') => 1,
            _ => return Err(wrong()),
        };
        let fields: Vec<_> = entry.splitn(count + 1, |&byte| byte == b' ').collect();
        let path = *fields.get(count).ok_or_else(wrong)?;
        let is_conflicted = count == 10;
        // Los permisos y el objeto que hay en el índice, y los permisos que hay en la carpeta.
        let (kept, now) = match count {
            8 => (Some((fields[4], fields[7])), fields[5]),
            10 => (Some((fields[4], fields[8])), fields[6]),
            _ => (None, &b""[..]),
        };
        let kept = kept.filter(|(mode, _)| mode.iter().any(|&byte| byte != b'0'));
        let is_submodule = kept.is_some_and(|(mode, _)| mode == SUBMODULE);
        // `XY`: la segunda dice qué le pasa en la carpeta.
        if count == 8 && fields[1].ends_with(b".") {
            continue;
        }
        dirty.files.push(DirtyFile {
            path: Some(path)
                .filter(|path| !path.is_empty())
                .ok_or_else(wrong)?,
            kept,
            is_repository: path.ends_with(b"/") || (now == SUBMODULE && !is_submodule),
            is_conflicted,
        });
    }
    Ok(dirty)
}

/// Un objeto, como lo da `git cat-file --batch`: `OBJETO CLASE TAMAÑO\n`, lo que lleva dentro y
/// otro salto. Da su clase y lo de dentro. Si no lo encuentra repite lo que se le ha preguntado,
/// `ÁRBOL:RUTA missing`, y es `None`.
pub(crate) fn object(output: &[u8]) -> Option<(&[u8], &[u8])> {
    let end = output.iter().position(|&byte| byte == b'\n')?;
    let mut fields = output[..end].split(|&byte| byte == b' ');
    let (id, kind, size) = (fields.next()?, fields.next()?, fields.next()?);
    let inside = line(&output[end + 1..]);
    let is_whole = text(size).parse() == Ok(inside.len());
    let is_id = id.iter().all(u8::is_ascii_hexdigit);
    (is_id && is_whole && fields.next().is_none()).then_some((kind, inside))
}

/// Lo que da `git check-attr -z`: `RUTA\0filter\0VALOR\0`. De cada ruta, su filtro.
pub(crate) fn attributes(output: &[u8]) -> Result<Vec<(&[u8], Option<OsString>)>> {
    let mut all = Vec::new();
    let mut parts = zero_ended(output);
    while let Some(path) = parts.next() {
        let value = parts.nth(1);
        let value = value.ok_or_else(|| Error::unexpected("los atributos"))?;
        all.push((path, os_string(value)));
    }
    Ok(all)
}

/// Un archivo que no es igual en un árbol que en otro.
pub(crate) struct Raw<'a> {
    /// Los objetos de antes y de después. Todo ceros es que no lo hay.
    pub(crate) ids: [&'a [u8]; 2],
    pub(crate) is_submodule: bool,
    pub(crate) difference: Difference,
}

/// El formato `--raw -z`: `:100644 100644 OBJETO OBJETO M\0RUTA\0`, con dos rutas en un cambio de
/// nombre.
pub(crate) fn raw(output: &[u8]) -> Result<Vec<Raw<'_>>> {
    let mut all = Vec::new();
    let mut parts = zero_ended(output);
    while let Some(line) = parts.next() {
        let wrong = || Error::unexpected("lo que cambia de un árbol a otro");
        let fields: Vec<_> = line.split(|&byte| byte == b' ').collect();
        let [old_mode, new_mode, old, new, status] = fields[..] else {
            return Err(wrong());
        };
        let first = path(parts.next().ok_or_else(wrong)?);
        let (path, kind) = match status.first() {
            Some(b'A') => (first, DifferenceKind::Added),
            Some(b'D') => (first, DifferenceKind::Deleted),
            Some(b'M') => (first, DifferenceKind::Modified),
            Some(b'T') => (first, DifferenceKind::Retyped),
            Some(b'R') => {
                let to = path(parts.next().ok_or_else(wrong)?);
                (to, DifferenceKind::Renamed { from: first })
            }
            _ => return Err(wrong()),
        };
        all.push(Raw {
            ids: [old, new],
            is_submodule: old_mode == b":160000" || new_mode == SUBMODULE,
            difference: Difference { path, kind },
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
pub(crate) fn zero_ended(output: &[u8]) -> impl Iterator<Item = &[u8]> {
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
pub(crate) fn os_string(bytes: &[u8]) -> Option<OsString> {
    Some(std::os::unix::ffi::OsStringExt::from_vec(bytes.to_vec()))
}

/// Los mismos bytes, si se le pueden dar a un programa.
#[cfg(windows)]
pub(crate) fn os_string(bytes: &[u8]) -> Option<OsString> {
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
                      global\0hook.a.b.command\nx\0local\0hook.c.event\npost-checkout\0\
                      global\0attr.tree\nHEAD\0local\0attr.tree\nHEAD:ñ\0";
        let found = programs(output.as_bytes()).unwrap();
        let names = |names: &[&str]| names.iter().map(OsString::from).collect();
        let expected = Programs {
            of_repository: names(&["a.b=c", "d", "e", "lfs"]),
            of_user: names(&["lfs", "mío"]),
            has_extensions: false,
            hooks: names(&["a.b", "c"]),
            has_checkout_hook: true,
            attributes: Some("HEAD:ñ".to_owned()),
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

    #[test]
    fn de_los_cambios_salen_los_de_la_carpeta() {
        let none = "0".repeat(40);
        let output = format!(
            "# branch.oid {ID}\0# branch.head main\0\
             1 M. N... 100644 100644 100644 {ID} {ID} preparado\0\
             1 AM N... 000000 100644 100644 {none} {ID} a  b\nc\0\
             1 .A N... 000000 000000 100644 {none} {none} apuntado\0\
             1 .M SC.. 160000 160000 160000 {ID} {ID} sub\0\
             1 .T S... 100644 100644 160000 {ID} {ID} otro\0\
             u UD N... 100644 100644 000000 100644 {ID} {ID} {none} conflicto\0\
             u DU N... 100644 000000 100644 100644 {ID} {none} {ID} borrado\0\
             ? dentro/\0"
        );
        let found = dirty(output.as_bytes()).unwrap();
        assert_eq!(found.commit, Some(ID.as_bytes()));
        let file = |path: &'static str, mode: &'static str, is_repository, is_conflicted| {
            let kept = Some((mode.as_bytes(), ID.as_bytes()));
            DirtyFile {
                path: path.as_bytes(),
                kept: kept.filter(|_| !mode.is_empty()),
                is_repository,
                is_conflicted,
            }
        };
        let expected = [
            file("a  b\nc", "100644", false, false),
            file("apuntado", "", false, false),
            file("sub", "160000", false, false),
            file("otro", "100644", true, false),
            file("conflicto", "100644", false, true),
            file("borrado", "", false, true),
            file("dentro/", "", true, false),
        ];
        assert_eq!(found.files, expected);
        assert_eq!(found.files[6].name(), b"dentro");
        let submodules = found.files.iter().filter(|file| file.is_submodule());
        assert_eq!(submodules.count(), 1);
        assert_eq!(dirty(b"# branch.oid (initial)\0").unwrap().commit, None);
        for wrong in ["x a\0", "1 .M N... a.txt\0", "\0", "? \0", "2 R. x\0"] {
            let error = dirty(wrong.as_bytes()).unwrap_err();
            assert_eq!(error.kind(), ErrorKind::Failed, "{wrong:?}");
        }
    }

    #[test]
    fn lo_que_cambia_de_un_arbol_a_otro_a_medias_es_un_error() {
        for wrong in [
            ":100644 100644 a b M\0",
            ":100644 100644 a b R100\0uno\0",
            ":100644 100644 a b X\0uno\0",
            ":100644 a b M\0uno\0",
        ] {
            assert!(raw(wrong.as_bytes()).is_err(), "{wrong:?}");
        }
        assert!(attributes(b"a\0filter\0").is_err());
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
