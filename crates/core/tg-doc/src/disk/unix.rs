//! Lo que un archivo lleva además de su contenido, en Linux y macOS.

use std::fs::{self, File, Metadata, Permissions};
use std::io;
use std::os::unix::fs::{MetadataExt, PermissionsExt, fchown};
use std::path::Path;
use std::time::SystemTime;

use super::NotKept;

/// Aquí se copia todo en [`keep`], con el archivo abierto.
pub(super) fn copy_everything_else(_: &Path, _: &Path) -> io::Result<()> {
    Ok(())
}

/// Le pone el dueño, el grupo, los permisos y los atributos extendidos.
pub(super) fn keep(original: &File, new: &File) -> io::Result<Vec<NotKept>> {
    let mut not_kept = Vec::new();
    let had = original.metadata()?;
    let has = new.metadata()?;
    let owner = (had.uid() != has.uid()).then_some(had.uid());
    let group = (had.gid() != has.gid()).then_some(had.gid());
    if (owner.is_some() || group.is_some()) && fchown(new, owner, group).is_err() {
        // Dar un archivo a otro solo puede hacerlo el administrador. A otro grupo del que se es
        // miembro, sí.
        if group.is_some() && fchown(new, None, group).is_err() {
            not_kept.push(NotKept::Group);
        }
        if owner.is_some() {
            not_kept.push(NotKept::Owner);
        }
    }
    let lost_group = not_kept.contains(&NotKept::Group);
    set_mode(new, mode_without_giving(had.mode(), &not_kept))?;
    // Después de los permisos, porque los que llevan nombre los cambian.
    if !copy_attributes(original, new, lost_group) {
        not_kept.push(NotKept::Attributes);
    }
    Ok(not_kept)
}

/// Los permisos que había, sin dárselos a quien no los tenía. Si el grupo es otro, le quedan los
/// de cualquiera; y el bit que hace que un programa se ejecute como su dueño o su grupo no pasa a
/// otro dueño ni a otro grupo.
fn mode_without_giving(mode: u32, not_kept: &[NotKept]) -> u32 {
    let mut mode = mode & 0o7777;
    if not_kept.contains(&NotKept::Owner) {
        mode &= !0o4000;
    }
    if not_kept.contains(&NotKept::Group) {
        let anyone = mode & 0o007;
        mode &= !0o2070 | (anyone << 3);
    }
    mode
}

/// Cuál es un archivo, de todos los que hay, y cómo está: su disco, su número en él, cuánto ocupa
/// y cuándo cambió. Aquí no se puede impedir que otro escriba en él, pero así se nota.
#[derive(PartialEq, Eq)]
pub(super) struct Identity {
    device: u64,
    number: u64,
    len: u64,
    modified: (i64, i64),
    changed: (i64, i64),
}

impl From<Metadata> for Identity {
    fn from(found: Metadata) -> Self {
        Self {
            device: found.dev(),
            number: found.ino(),
            len: found.size(),
            modified: (found.mtime(), found.mtime_nsec()),
            changed: (found.ctime(), found.ctime_nsec()),
        }
    }
}

pub(super) fn identity(file: &File) -> io::Result<Identity> {
    file.metadata().map(Identity::from)
}

pub(super) fn identity_at(path: &Path) -> io::Result<Identity> {
    fs::metadata(path).map(Identity::from)
}

/// Aquí el sistema ya dice por qué.
pub(super) fn why_not_removed(_: &Path) -> Option<io::Error> {
    None
}

/// La última vez que alguien escribió en un archivo aparte.
pub(super) fn last_used(found: &Metadata) -> io::Result<SystemTime> {
    found.modified()
}

pub(super) fn other_names(original: &File) -> io::Result<bool> {
    Ok(original.metadata()?.nlink() > 1)
}

pub(super) fn set_mode(file: &File, mode: u32) -> io::Result<()> {
    file.set_permissions(Permissions::from_mode(mode))
}

/// Que el cambio de nombre llegue al disco: quien guarda borra después la copia de lo no
/// guardado. Hay discos que no lo saben hacer, y entonces se queda en lo que haga el sistema.
pub(super) fn sync_folder(path: &Path) {
    if let Some(folder) = path.parent() {
        let _ = File::open(folder).and_then(|folder| folder.sync_all());
    }
}

/// Deja en `new` los atributos extendidos de `original`, y solo esos: una carpeta puede dar los
/// suyos a lo que se crea en ella. Dice si se ha podido con todos.
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn copy_attributes(original: &File, new: &File, lost_group: bool) -> bool {
    use rustix::fs::{XattrFlags, fremovexattr, fsetxattr};

    let (Ok(wanted), Ok(present)) = (attributes(original), attributes(new)) else {
        return false;
    };
    let mut is_done = true;
    for (name, _) in &present {
        if !wanted.iter().any(|(other, _)| other == name) {
            is_done &= fremovexattr(new, name.as_slice()).is_ok();
        }
    }
    for (name, value) in &wanted {
        // Dentro van los permisos del grupo, que ahora es otro.
        let is_for_other_group = lost_group && name.starts_with(b"system.");
        is_done &= present.contains(&(name.clone(), value.clone()))
            || !is_for_other_group
                && fsetxattr(new, name.as_slice(), value, XattrFlags::empty()).is_ok();
    }
    is_done
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn copy_attributes(_: &File, _: &File, _: bool) -> bool {
    true
}

/// Los atributos extendidos que son del usuario, con su valor. Un disco que no los tiene no tiene
/// ninguno.
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn attributes(file: &File) -> rustix::io::Result<Vec<(Vec<u8>, Vec<u8>)>> {
    use rustix::buffer::spare_capacity;
    use rustix::fs::{fgetxattr, fgetxattr_query, flistxattr, flistxattr_query};
    use rustix::io::Errno;

    let mut names = match flistxattr_query(file) {
        Err(Errno::NOTSUP) => return Ok(Vec::new()),
        size => Vec::with_capacity(size?),
    };
    if names.capacity() > 0 {
        flistxattr(file, spare_capacity(&mut names))?;
    }
    let mut attributes = Vec::new();
    for name in names.split(|byte| *byte == 0) {
        if !is_for_user(name) {
            continue;
        }
        let mut value = Vec::with_capacity(fgetxattr_query(file, name)?);
        if value.capacity() > 0 {
            fgetxattr(file, name, spare_capacity(&mut value))?;
        }
        attributes.push((name.to_vec(), value));
    }
    Ok(attributes)
}

/// Los que se copian. Los demás de Linux los pone el sistema: los hay que son una firma del
/// contenido.
#[cfg(target_os = "linux")]
fn is_for_user(name: &[u8]) -> bool {
    name.starts_with(b"user.") || name.starts_with(b"system.") || name == b"security.selinux"
}

/// Los que se copian: todos menos dos, que pone macOS y no deja tocar.
#[cfg(target_os = "macos")]
fn is_for_user(name: &[u8]) -> bool {
    !name.is_empty() && name != b"com.apple.provenance" && name != b"com.apple.macl"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_otro_dueno_o_a_otro_grupo_no_se_le_da_nada_que_no_tuviera_cualquiera() {
        use NotKept::{Group, Owner};

        for (mode, not_kept, expected) in [
            (0o100_644, &[][..], 0o644),
            (0o106_755, &[], 0o6755),
            (0o106_755, &[Owner], 0o2755),
            (0o106_755, &[Group], 0o4755),
            // El grupo podía escribir y los demás no.
            (0o100_664, &[Group], 0o644),
            (0o100_640, &[Group], 0o600),
            (0o100_640, &[Owner], 0o640),
            // Y al revés tampoco se le da lo que no tenía.
            (0o100_604, &[Group], 0o604),
            (0o106_770, &[Group, Owner], 0o700),
        ] {
            let found = mode_without_giving(mode, not_kept);
            assert_eq!(found, expected, "{mode:o} {not_kept:?}: {found:o}");
        }
    }
}
