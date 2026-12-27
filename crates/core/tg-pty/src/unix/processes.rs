//! Los procesos que hay.

use std::io;

use super::tree::Listed;

/// Los que se ven desde este proceso. La lista no es una foto: uno que nace
/// mientras se hace puede no estar.
#[cfg(target_os = "linux")]
pub(super) fn list() -> io::Result<Vec<Listed>> {
    let mut all = Vec::new();
    for entry in std::fs::read_dir("/proc")? {
        let path = entry?.path();
        let digits = path.file_name().map(|name| name.as_encoded_bytes());
        if digits.is_some_and(|name| name.iter().all(u8::is_ascii_digit)) {
            // El que acaba mientras tanto ya no se puede leer.
            let stat = std::fs::read(path.join("stat")).unwrap_or_default();
            all.extend(Listed::from_stat(&stat));
        }
    }
    Ok(all)
}

/// Los que se ven desde este proceso. La lista no es una foto: uno que nace
/// mientras se hace puede no estar.
#[cfg(target_os = "macos")]
pub(super) fn list() -> io::Result<Vec<Listed>> {
    let mut pids: Vec<libc::pid_t> = vec![0; 4096];
    loop {
        let size = size_of_val(&*pids) as libc::c_int;
        // SAFETY: `pids` mide `size` bytes, y son enteros: vale cualquier cosa
        // que escriba ahí.
        let count = unsafe { libc::proc_listallpids(pids.as_mut_ptr().cast(), size) };
        // Cuántos hay, no cuántos bytes. El final no se busca por un 0, que es
        // también el número de un proceso, el del propio sistema.
        let count = match usize::try_from(count) {
            Ok(count @ 1..) => count,
            _ => return Err(io::Error::last_os_error()),
        };
        // Si no ha sobrado sitio, puede que falten.
        if count < pids.len() {
            pids.truncate(count);
            break;
        }
        pids = vec![0; pids.len() * 2];
    }
    Ok(pids.into_iter().filter_map(look).collect())
}

/// El proceso `pid`, o `None` si ya ha acabado.
#[cfg(target_os = "macos")]
fn look(pid: libc::pid_t) -> Option<Listed> {
    // La corta la da el sistema de cualquier proceso; la larga, solo de los del
    // mismo usuario.
    let mut info = std::mem::MaybeUninit::<libc::proc_bsdshortinfo>::uninit();
    let size = size_of_val(&info) as libc::c_int;
    // SAFETY: `info` mide `size` bytes.
    let written = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDT_SHORTBSDINFO,
            0,
            info.as_mut_ptr().cast(),
            size,
        )
    };
    if written != size {
        return None;
    }
    // SAFETY: el sistema acaba de decir que la ha escrito entera.
    let info = unsafe { info.assume_init() };
    let process = rustix::process::Pid::from_raw(pid)?;
    Some(Listed {
        pid,
        parent: info.pbsi_ppid.try_into().ok()?,
        group: info.pbsi_pgid.try_into().ok()?,
        session: rustix::process::getsid(Some(process)).ok()?.as_raw_pid(),
    })
}

#[cfg(test)]
mod tests {
    use rustix::process::{getpgrp, getpid, getppid, getsid};

    use super::*;

    /// El 1 es de los más antiguos: si la lista se cortara, faltaría.
    #[test]
    fn la_lista_lleva_a_este_proceso_a_su_padre_y_al_primero() {
        let all = list().unwrap();
        let me = Listed {
            pid: getpid().as_raw_pid(),
            parent: getppid().unwrap().as_raw_pid(),
            group: getpgrp().as_raw_pid(),
            session: getsid(None).unwrap().as_raw_pid(),
        };
        let found = |pid| all.iter().find(|process| process.pid == pid);
        assert_eq!(found(me.pid), Some(&me), "{all:?}");
        for other in [me.parent, 1] {
            assert!(found(other).is_some(), "falta el {other}: {all:?}");
        }
    }
}
