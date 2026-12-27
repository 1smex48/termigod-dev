//! El registro de fallos: dónde ha fallado el programa, si falla.
//!
//! Sin consola, un fallo cierra la ventana y no deja ni rastro. Aquí se apunta el sitio del
//! código y nada más: el texto del fallo puede llevar trozos de lo que se estaba tratando,
//! como una línea del terminal, y este archivo es para mandarlo.

use std::fs::{self, File};
use std::io::Write as _;
use std::panic::{self, Location};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

/// Desde ahora, cada fallo añade una línea a `file`, además de lo que ya se hiciera.
pub(crate) fn record_to(file: PathBuf) {
    let before = panic::take_hook();
    panic::set_hook(Box::new(move |info| {
        let thread = thread::current();
        // Si no se puede escribir, no hay a quién decírselo.
        _ = append(&file, &line(info.location(), thread.name()));
        before(info);
    }));
}

/// Los segundos desde 1970, para saber cuándo fue.
pub(crate) fn unix_time() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_secs())
}

fn line(location: Option<&Location<'_>>, thread: Option<&str>) -> String {
    let place = location.map_or_else(
        || "?".to_owned(),
        |place| {
            format!(
                "{}:{}:{}",
                source(place.file()),
                place.line(),
                place.column()
            )
        },
    );
    format!(
        "time={} version={} os={} thread={} at={place}\n",
        unix_time(),
        crate::VERSION,
        std::env::consts::OS,
        thread.unwrap_or("?"),
    )
}

/// Un archivo de código sin la carpeta de quien compiló, que lleva su nombre: los de otros
/// paquetes, desde la carpeta en la que cargo los guarda.
fn source(file: &str) -> &str {
    let known = ["registry", "library", "crates"];
    let mut start = 0;
    for part in file.split_inclusive(['/', '\\']) {
        if known.contains(&part.trim_end_matches(['/', '\\'])) {
            return file.get(start..).unwrap_or("?");
        }
        start += part.len();
    }
    file.rsplit(['/', '\\']).next().unwrap_or("?")
}

fn append(file: &Path, line: &str) -> std::io::Result<()> {
    if let Some(folder) = file.parent() {
        fs::create_dir_all(folder)?;
    }
    File::options()
        .create(true)
        .append(true)
        .open(file)?
        .write_all(line.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Folder;

    #[test]
    fn dice_donde_y_nada_de_lo_que_se_trataba() {
        let line = line(Some(Location::caller()), Some("main"));
        assert!(line.starts_with("time="));
        assert!(line.contains(concat!(" version=", env!("TERMIGOD_VERSION"), " os=")));
        assert!(line.contains(" thread=main at=crates"), "{line}");
        assert!(line.contains("crash.rs:"));
        assert_eq!(line.matches('\n').count(), 1);
    }

    #[test]
    fn la_carpeta_de_quien_compilo_no_sale() {
        for (file, expected) in [
            (
                r"C:\Users\alguien\.cargo\registry\src\index-1\gpui-pre-0.3.15\src\app.rs",
                r"registry\src\index-1\gpui-pre-0.3.15\src\app.rs",
            ),
            (
                "/home/alguien/.cargo/registry/src/index-1/x-1.0.0/src/lib.rs",
                "registry/src/index-1/x-1.0.0/src/lib.rs",
            ),
            (
                "/rustc/abc/library/core/src/str/mod.rs",
                "library/core/src/str/mod.rs",
            ),
            (r"crates\ui\tg-ui\src\lib.rs", r"crates\ui\tg-ui\src\lib.rs"),
            ("/home/alguien/otro/src/lib.rs", "lib.rs"),
            ("lib.rs", "lib.rs"),
        ] {
            assert_eq!(source(file), expected);
        }
    }

    #[test]
    fn un_fallo_va_detras_del_anterior_aunque_no_haya_carpeta() {
        let folder = Folder::new("fallos");
        let file = folder.path().join("nueva").join("crash.log");
        append(&file, "uno\n").unwrap();
        append(&file, "dos\n").unwrap();
        assert_eq!(fs::read_to_string(file).unwrap(), "uno\ndos\n");
    }
}
