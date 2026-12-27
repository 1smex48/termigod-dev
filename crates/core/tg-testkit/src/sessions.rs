//! Las sesiones que graba `tg-term`, en una carpeta que no está en git.
//!
//! Una grabación lleva resúmenes de lo que vio el núcleo, así que al pasarla por
//! otro se sabe si ve lo mismo. Cómo se lee la sabe `tg-term`, y esta biblioteca no
//! lo puede nombrar: los tests de ese crate la usan, y tendrían dos copias de sus
//! tipos. Se lo da el binario `vt-suite`, en [`Sessions::replay`].
//!
//! # Nada de lo que hay dentro sale de aquí
//!
//! Una sesión lleva todo lo que salió por el terminal de alguien. De ella se dice el
//! nombre de su archivo, cuánto se ha comprobado y lo que ponga [`ReplayEnd`]; si el
//! núcleo entra en pánico, solo dónde, como en las capturas.

use std::fs::{self, File};
use std::path::{Path, PathBuf};

use crate::captures::{list, quietly};
use crate::show::show_path;
use crate::suite::NewBackend;

/// Las sesiones que se piden, y cómo se reproduce una.
pub struct Sessions {
    /// Dónde están. Las carpetas que haya dentro no se miran.
    pub dir: PathBuf,
    /// En lo que acaba el nombre de una, sin el punto.
    pub extension: &'static str,
    /// Cómo se reproduce.
    pub replay: Box<Replay>,
}

/// Reproduce una sesión en un núcleo recién creado.
pub type Replay = dyn FnMut(File, &mut NewBackend) -> Replayed;

/// Lo que ha dado una sesión.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Replayed {
    /// Cuántos resúmenes coinciden.
    pub summaries: u64,
    /// Cuántos bytes de lo que escribió el programa se le han dado al núcleo.
    pub bytes: u64,
    /// Cómo ha acabado.
    pub end: ReplayEnd,
}

/// Cómo ha acabado una sesión. Los textos se enseñan tal cual: no pueden llevar nada
/// de lo que hay en ella.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReplayEnd {
    /// Entera y sin diferencias.
    Complete,
    /// Se acaba antes de tiempo: la app murió, la está escribiendo todavía o la cortó
    /// ella misma, porque ocupaba demasiado, por el disco o por un fallo. Vale hasta
    /// ahí, que es lo que dice.
    Cut(String),
    /// No se puede reproducir, o no sale lo mismo.
    Failed(String),
}

/// Pasa todas por ese backend. Da lo que hay que poner en el informe, y es un error
/// si alguna falla o si no se ha comprobado nada.
pub(crate) fn verify_sessions(
    sessions: &mut Sessions,
    new_backend: &mut NewBackend,
) -> Result<String, String> {
    let Sessions {
        dir,
        extension,
        replay,
    } = sessions;
    let files = list(dir, extension)?;
    let shown = show_path(dir);
    if files.is_empty() {
        return Err(if dir.exists() {
            format!("No hay ninguna sesión (`*.{extension}`) en {shown}")
        } else {
            format!("No está la carpeta {shown}")
        });
    }
    let (mut summaries, mut bytes, mut cut, mut failed) = (0, 0, 0, 0);
    let mut notes = String::new();
    for file in &files {
        let replayed = open(file).and_then(|recording| {
            quietly(|| replay(recording, new_backend))
                .map_err(|place| format!("el núcleo entró en pánico en {place}"))
        });
        let end = match replayed {
            Ok(replayed) => {
                summaries += replayed.summaries;
                bytes += replayed.bytes;
                replayed.end
            }
            Err(problem) => ReplayEnd::Failed(problem),
        };
        let note = match end {
            ReplayEnd::Complete => continue,
            ReplayEnd::Cut(how) => {
                cut += 1;
                format!("vale hasta donde llega: {how}")
            }
            ReplayEnd::Failed(problem) => {
                failed += 1;
                problem
            }
        };
        let name = show_path(Path::new(file.file_name().unwrap_or_default()));
        notes.push_str(&format!("\n- sesión «{name}»: {note}"));
    }
    if summaries == 0 && failed == 0 {
        notes.push_str("\n- ninguna llega a un resumen, así que no se ha comprobado nada");
    }
    let report = format!(
        "{} sesiones de {shown}, {summaries} resúmenes, {bytes} bytes, cortadas: {cut}, con \
         fallos: {failed}{notes}",
        files.len()
    );
    if summaries == 0 || failed > 0 {
        Err(report)
    } else {
        Ok(report)
    }
}

/// Abre una para leerla. Antes mira que sea un archivo: abrir una tubería con ese
/// nombre se quedaría esperando a que alguien escriba en ella.
fn open(file: &Path) -> Result<File, String> {
    let unreadable = |error| format!("no se puede abrir: {error}");
    if !fs::metadata(file).map_err(unreadable)?.is_file() {
        return Err("no es un archivo".to_owned());
    }
    File::open(file).map_err(unreadable)
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use super::*;

    const SECRET: &str = "SECRETO";

    /// Una carpeta temporal con esos archivos, que se borra al soltarla.
    struct Folder(PathBuf);

    impl Folder {
        fn new(label: &str, files: &[&str]) -> Self {
            let name = format!("tg-testkit-{}-sesiones-{label}", std::process::id());
            let path = std::env::temp_dir().join(name);
            fs::create_dir_all(&path).unwrap();
            for file in files {
                fs::write(path.join(file), SECRET).unwrap();
            }
            Self(path)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// Pasa las sesiones de esa carpeta. El núcleo no se puede crear, y lo dice con
    /// [`SECRET`].
    fn verify(
        folder: &Folder,
        replay: impl FnMut(File, &mut NewBackend) -> Replayed + 'static,
    ) -> Result<String, String> {
        let mut sessions = Sessions {
            dir: folder.0.clone(),
            extension: "tgrec",
            replay: Box::new(replay),
        };
        verify_sessions(&mut sessions, &mut |_, _, _| {
            Err(tg_vt::Error::new(SECRET, SECRET))
        })
    }

    /// Cada archivo llega abierto y en orden, con el núcleo con el que se prueba.
    #[test]
    fn se_reproduce_cada_una_en_el_backend_que_se_da() {
        let folder = Folder::new("orden", &["b.tgrec", "a.tgrec", "c.txt"]);
        fs::write(folder.0.join("a.tgrec"), "a").unwrap();
        let report = verify(&folder, |mut recording, new_backend| {
            let size = tg_vt::GridSize::new(3, 2).unwrap();
            let options = crate::CORPUS_OPTIONS;
            let refused = new_backend(size, options, crate::CORPUS_INPUT);
            assert_eq!(refused.err().unwrap().detail(), SECRET);
            let mut text = String::new();
            std::io::Read::read_to_string(&mut recording, &mut text).unwrap();
            Replayed {
                summaries: 1,
                bytes: 10,
                end: ReplayEnd::Cut(text.to_lowercase()),
            }
        })
        .unwrap();
        let (head, notes) = report.split_once('\n').unwrap();
        assert!(head.starts_with("2 sesiones de "), "{head}");
        assert!(
            head.ends_with(", 2 resúmenes, 20 bytes, cortadas: 2, con fallos: 0"),
            "{head}"
        );
        assert_eq!(
            notes,
            "- sesión «a.tgrec»: vale hasta donde llega: a\n\
             - sesión «b.tgrec»: vale hasta donde llega: secreto"
        );
    }

    /// El mensaje de un pánico lo escribe Rust en la salida de errores antes de que
    /// nadie lo recoja, así que se mira todo lo que escribe un proceso: este mismo
    /// test, lanzado otra vez.
    #[test]
    fn un_panico_del_nucleo_es_un_fallo_y_no_se_ensena_lo_que_dice() {
        const CHILD: &str = "TG_TESTKIT_SESSION_PANIC_CHILD";
        if std::env::var_os(CHILD).is_some() {
            let folder = Folder::new("panico", &["a.tgrec", "b.tgrec"]);
            let mut turn = 0;
            let report = verify(&folder, move |_, _| {
                turn += 1;
                assert!(turn != 1, "no sé qué hacer con {SECRET}");
                Replayed {
                    summaries: 1,
                    bytes: 0,
                    end: ReplayEnd::Complete,
                }
            });
            println!("{}", report.unwrap_err());
            return;
        }
        let name = "sessions::tests::un_panico_del_nucleo_es_un_fallo_y_no_se_ensena_lo_que_dice";
        let output = Command::new(std::env::current_exe().unwrap())
            .args([name, "--exact", "--nocapture"])
            .env(CHILD, "1")
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{stdout}\n{stderr}");
        for part in [
            "2 sesiones de ",
            ", 1 resúmenes, 0 bytes, cortadas: 0, con fallos: 1\n",
            "\n- sesión «a.tgrec»: el núcleo entró en pánico en sessions.rs:",
        ] {
            assert!(stdout.contains(part), "falta «{part}» en {stdout}");
        }
        for text in [stdout, stderr] {
            assert!(!text.contains(SECRET), "{text}");
        }
    }
}
