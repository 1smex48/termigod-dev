use std::cell::Cell;

use super::*;
use crate::testing::{TempDir, make_old};

/// Lo que falla unas cuantas veces con ese error y después sale bien, y cuántas se intentó.
fn after(failures: u32, error: impl Fn() -> io::Error) -> (io::Result<()>, u32) {
    let tries = Cell::new(0);
    let done = insist(|| {
        tries.set(tries.get() + 1);
        if tries.get() <= failures {
            return Err(error());
        }
        Ok(())
    });
    (done, tries.get())
}

#[test]
fn lo_que_falta_un_momento_se_espera() {
    let missing = || io::ErrorKind::NotFound.into();
    let (done, tries) = after(3, missing);
    assert!(done.is_ok());
    assert_eq!(tries, 4);
    // Y si no vuelve, se dice enseguida: es que lo han borrado.
    let (done, tries) = after(u32::MAX, missing);
    assert_eq!(done.unwrap_err().kind(), io::ErrorKind::NotFound);
    assert_eq!(tries, 11);
}

#[test]
fn solo_se_espera_lo_que_se_puede_arreglar_solo() {
    let (done, tries) = after(3, || io::ErrorKind::StorageFull.into());
    assert!(done.is_err());
    assert_eq!(tries, 1);
    // En Windows, sin permiso puede ser que otro lo esté cambiando. En los demás, no.
    let (done, tries) = after(3, || io::ErrorKind::PermissionDenied.into());
    assert_eq!(
        (done.is_ok(), tries),
        if cfg!(windows) { (true, 4) } else { (false, 1) }
    );
}

#[cfg(windows)]
#[test]
fn lo_que_tiene_otro_programa_se_espera() {
    for code in [32, 33] {
        let (done, tries) = after(3, || io::Error::from_raw_os_error(code));
        assert!(done.is_ok(), "{code}");
        assert_eq!(tries, 4, "{code}");
    }
}

#[cfg(windows)]
#[test]
fn no_llegar_al_disco_no_es_que_no_este() {
    let path = Path::new(r"C:\a.txt");
    for (code, expected) in [(2, true), (3, true), (15, false), (53, false), (67, false)] {
        let error = io::Error::from_raw_os_error(code);
        assert_eq!(is_missing(path, &error), expected, "{code}");
    }
    // Una unidad que no está: la última que no exista, que las hay de sobra.
    let mut absent = ('D'..='Z').rev().map(|letter| format!("{letter}:\\"));
    if let Some(root) = absent.find(|root| !Path::new(root).exists()) {
        let error = io::Error::from_raw_os_error(3);
        assert!(
            !is_missing(&Path::new(&root).join("a.txt"), &error),
            "{root}"
        );
    }
}

#[test]
fn la_huella_es_la_misma_de_una_vez_y_a_trozos() {
    for len in [0, 1, 64 * 1024 - 1, 64 * 1024, 200_000] {
        let bytes: Vec<u8> = (0..len).map(|n| (n % 251) as u8).collect();
        let found = Fingerprint::read(bytes.as_slice()).unwrap();
        assert!(found == Fingerprint::of(&bytes), "{len}");
        assert_eq!(found.len(), len as u64);
    }
    // El de «abc», del estándar (FIPS 180-4).
    let abc = Fingerprint::of(b"abc").sha256;
    assert_eq!(abc[..4], [0xBA, 0x78, 0x16, 0xBF]);
}

#[test]
fn solo_son_suyos_los_nombres_que_pone() {
    for (name, expected) in [
        (".termigod-12-0.tmp", true),
        (".termigod-12-.tmp", false),
        (".termigod--0.tmp", false),
        (".termigod-12-0-1.tmp", false),
        (".termigod-12-0.tmp.txt", false),
        (".termigod-1a-0.tmp", false),
        ("termigod-12-0.tmp", false),
    ] {
        assert_eq!(is_temporary(name), expected, "{name}");
    }
}

#[test]
fn el_que_esta_escribiendo_otro_no_se_quita() {
    let folder = TempDir::new("vivo");
    let path = folder.file("a.txt", "una");
    make_old(&path);
    for bytes in [&b"dos"[..], b""] {
        let theirs = Temporary::create(folder.path()).unwrap();
        // Al empezar a guardar, cada uno quita los que parecen de una app muerta.
        let is_there_after_another_starts = || {
            drop(Temporary::create(folder.path()).unwrap());
            theirs.path.exists()
        };
        // En Windows, desde aquí hasta que se escribe tiene la fecha del original.
        system::copy_everything_else(&path, &theirs.path).unwrap();
        assert!(is_there_after_another_starts(), "{}", bytes.len());
        // Y después, con el archivo aún abierto, la de creación.
        let file = theirs.write(bytes).unwrap();
        system::keep(&File::open(&path).unwrap(), &file).unwrap();
        assert!(is_there_after_another_starts(), "{}", bytes.len());
    }
    assert_eq!(folder.names(), ["a.txt"]);
}

#[test]
fn si_no_se_le_puede_dar_otro_nombre_tampoco_se_pisa_lo_que_haya() {
    let folder = TempDir::new("sin-enlaces-duros");
    let path = folder.file("a.txt", "una");
    let new = Temporary::create(folder.path()).unwrap();
    // Falla porque ya no está, y no porque el disco no sepa hacerlo: aquí da igual.
    fs::remove_file(&new.path).unwrap();
    assert!(!new.put_where_nothing_is(&path).unwrap());
    assert_eq!(fs::read(&path).unwrap(), b"una");
}

#[cfg(windows)]
#[test]
fn si_un_antivirus_mira_el_nuevo_se_espera() {
    use crate::testing::while_held;

    let folder = TempDir::new("antivirus");
    let path = folder.file("a.txt", "una");
    let new = Temporary::create(folder.path()).unwrap();
    while_held(&new.path, || new.write_new(b"dos", None)).unwrap();
    assert_eq!(fs::read(&new.path).unwrap(), b"dos");
    while_held(&new.path, || system::copy_everything_else(&path, &new.path)).unwrap();
    assert_eq!(fs::read(&new.path).unwrap(), b"una");
}

#[cfg(windows)]
#[test]
fn si_lo_tiene_otro_el_motivo_es_ese_y_si_no_el_que_daba_windows() {
    use crate::testing::{other_program, share};

    let folder = TempDir::new("motivo");
    let path = folder.file("a.txt", "una");
    let why = |path: &Path, code| {
        let error = io::Error::from_raw_os_error(code);
        why_not_replaced(path, error).raw_os_error().unwrap()
    };
    // 5 es que no hay permiso; 32, que lo tiene otro, y 112, que el disco está lleno.
    assert_eq!(why(&path, 5), 5);
    assert_eq!(why(&folder.path().join("no"), 5), 5);
    let _other = other_program(&path, share::READ | share::WRITE);
    assert_eq!(why(&path, 5), 32);
    assert_eq!(why(&path, 112), 112);
}
