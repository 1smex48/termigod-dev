//! Lo que un archivo lleva además de su contenido, en Windows.
//!
//! Los permisos puestos a mano (ACL) y el dueño no se pueden copiar, ni saber si los hay, sin
//! llamar a la API de Windows, que en este crate no se permite: el archivo pasa a tener los de su
//! carpeta. Está en la nota 0022.

use std::fs::{self, File, FileTimes, Metadata, OpenOptions};
use std::io;
use std::os::windows::fs::{FileTimesExt, OpenOptionsExt};
use std::path::Path;
use std::time::SystemTime;

use winapi_util::file;

use super::{NotKept, insist};

/// Deja en `to` una copia de `from`. Lo que interesa no es el contenido, que después se cambia,
/// sino lo que Windows copia con él: los atributos y los flujos alternativos. La compresión no: pasa
/// a ser la de la carpeta.
pub(super) fn copy_everything_else(from: &Path, to: &Path) -> io::Result<()> {
    insist(|| fs::copy(from, to)).map(drop)
}

/// Le deja la fecha de creación que tenía. Lo demás ya está copiado.
pub(super) fn keep(original: &File, new: &File) -> io::Result<Vec<NotKept>> {
    let created = original.metadata()?.created()?;
    new.set_times(FileTimes::new().set_created(created))?;
    Ok(Vec::new())
}

/// Quien lo abra con esto deja a los demás leerlo y quitarlo, y no escribir en él.
pub(super) fn deny_writing(options: &mut OpenOptions) {
    const FILE_SHARE_READ: u32 = 1;
    const FILE_SHARE_DELETE: u32 = 4;
    options.share_mode(FILE_SHARE_READ | FILE_SHARE_DELETE);
}

/// Cuál es un archivo, de todos los que hay: su disco y su número en él.
#[derive(PartialEq, Eq)]
pub(super) struct Identity {
    volume: u64,
    index: u64,
}

pub(super) fn identity(file: &File) -> io::Result<Identity> {
    let found = file::information(file)?;
    Ok(Identity {
        volume: found.volume_serial_number(),
        index: found.file_index(),
    })
}

pub(super) fn identity_at(path: &Path) -> io::Result<Identity> {
    // Sin pedir leerlo: así no estorba a nadie, ni nadie lo impide.
    const FILE_READ_ATTRIBUTES: u32 = 0x80;
    let mut options = File::options();
    identity(&options.access_mode(FILE_READ_ATTRIBUTES).open(path)?)
}

/// Lo que dice Windows al pedirle quitar ese archivo, sin quitarlo, o `None` si se puede.
pub(super) fn why_not_removed(path: &Path) -> Option<io::Error> {
    const DELETE: u32 = 0x1_0000;
    File::options().access_mode(DELETE).open(path).err()
}

/// La última vez que alguien usó un archivo aparte. Sus dos fechas pueden ser las del original:
/// primero la de modificación, que se copia con él, y al final la de creación.
pub(super) fn last_used(found: &Metadata) -> io::Result<SystemTime> {
    Ok(found.created()?.max(found.modified()?))
}

pub(super) fn other_names(original: &File) -> io::Result<bool> {
    Ok(file::information(original)?.number_of_links() > 1)
}

pub(super) fn set_mode(_: &File, _: u32) -> io::Result<()> {
    Ok(())
}

/// Windows no deja pedir que un cambio de nombre llegue ya al disco sin su API: si se va la luz
/// justo después, puede quedar el de antes, entero.
pub(super) fn sync_folder(_: &Path) {}
