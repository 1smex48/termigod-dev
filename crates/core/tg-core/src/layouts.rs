//! Las disposiciones en el disco: un archivo por superficie, y otro que dice cuál
//! se veía. Cómo se guardan, sin que quede una a medias y por turnos si hay dos
//! apps, es de [`tg_settings::store`].

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use tg_settings::store::{self, StoreError};
use tg_settings::{MissingFolder, Os, recordings_dir};
use tg_types::{LayoutSpec, Surface};

/// La carpeta de las disposiciones: `layouts`, junto a la de las grabaciones
/// ([`recordings_dir`]). Falla si falta la variable de la que sale.
///
/// | Sistema | Ruta |
/// |---|---|
/// | Windows | `%LOCALAPPDATA%\Termigod\layouts` |
/// | Linux | `$XDG_STATE_HOME/termigod/layouts` o, sin esa variable, `$HOME/.local/state/termigod/layouts` |
/// | macOS | `$HOME/Library/Application Support/Termigod/layouts` |
///
/// No es la de los ajustes: las escribe la app, y dependen de la pantalla de cada
/// equipo.
pub fn layouts_dir(
    os: Os,
    var: impl Fn(&str) -> Option<OsString>,
) -> Result<PathBuf, MissingFolder> {
    Ok(recordings_dir(os, var)?.with_file_name("layouts"))
}

fn file_name(surface: Surface) -> &'static str {
    match surface {
        Surface::TerminalFirst => "terminal-first.json",
        Surface::EditorFirst => "editor-first.json",
        Surface::AgentsFirst => "agents-first.json",
    }
}

/// El archivo que dice qué superficie se veía. Lleva solo su nombre.
const SURFACE_FILE: &str = "surface.json";

/// El que dice cuál eligió el usuario como pantalla principal. Va aparte porque el otro se
/// escribe sin que nadie elija nada.
const MAIN_SURFACE_FILE: &str = "main-surface.json";

/// Lee la disposición guardada de una superficie, o `None` si no hay ninguna. El
/// error es para enseñárselo a una persona. El archivo se deja como está.
pub(crate) fn load(folder: &Path, surface: Surface) -> Result<Option<LayoutSpec>, StoreError> {
    store::load(folder, file_name(surface))
}

/// Qué superficie se veía, o `None` si no se ha apuntado nunca. Falla como
/// [`load`].
pub(crate) fn load_surface(folder: &Path) -> Result<Option<Surface>, StoreError> {
    store::load(folder, SURFACE_FILE)
}

/// Qué pantalla principal eligió el usuario, o `None` si no ha elegido ninguna. Falla como
/// [`load`].
pub(crate) fn load_main_surface(folder: &Path) -> Result<Option<Surface>, StoreError> {
    store::load(folder, MAIN_SURFACE_FILE)
}

/// Guarda la disposición de una superficie. Al volver ya está en el disco.
///
/// Lo que había y no se entiende se queda al lado, acabado en `.bak`: qué se aparta y qué no lo
/// dice [`store::save`].
pub(crate) fn save(folder: &Path, surface: Surface, layout: &LayoutSpec) -> Result<(), StoreError> {
    store::save(folder, file_name(surface), layout)
}

/// Apunta qué superficie se ve, igual que [`save`].
pub(crate) fn save_surface(folder: &Path, surface: Surface) -> Result<(), StoreError> {
    store::save(folder, SURFACE_FILE, &surface)
}

/// Apunta la pantalla principal que ha elegido el usuario, igual que [`save`].
pub(crate) fn save_main_surface(folder: &Path, surface: Surface) -> Result<(), StoreError> {
    store::save(folder, MAIN_SURFACE_FILE, &surface)
}

#[cfg(test)]
mod tests {
    use std::fs::{self, File};
    use std::thread::{self, ScopedJoinHandle};
    use std::time::{Duration, Instant};

    use tg_settings::store::MAX_BYTES;
    use tg_types::{Axis, LayoutNode, PanelId, PanelKind, SessionId, preset};

    use super::*;

    const SURFACE: Surface = Surface::TerminalFirst;

    /// El archivo con el que `store` se turna con otra app.
    const TURN_FILE: &str = "lock";

    struct Folder(PathBuf);

    impl Folder {
        /// Una carpeta que todavía no existe.
        fn new(label: &str) -> Self {
            let name = format!("tg-core-layouts-{}-{label}", std::process::id());
            Self(std::env::temp_dir().join(name))
        }

        fn write(&self, text: impl AsRef<[u8]>) {
            fs::create_dir_all(&self.0).unwrap();
            fs::write(self.0.join("terminal-first.json"), text).unwrap();
        }

        fn names(&self) -> Vec<String> {
            let files = fs::read_dir(&self.0).unwrap();
            let names = files.map(|file| file.unwrap().file_name().into_string().unwrap());
            // El del turno está siempre que se haya guardado algo.
            let mut names: Vec<_> = names.filter(|name| name != TURN_FILE).collect();
            names.sort();
            names
        }

        /// Lo que se dice de lo que hay, sin la ruta.
        fn problem(&self) -> String {
            let error = load(&self.0, SURFACE).unwrap_err().to_string();
            let path = self.0.join("terminal-first.json").display().to_string();
            error.replace(&path, "archivo")
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn cada_superficie_va_a_su_archivo() {
        let folder = Folder::new("ida");
        for surface in Surface::ALL {
            assert_eq!(load(&folder.0, surface), Ok(None));
            save(&folder.0, surface, &preset(surface)).unwrap();
        }
        for surface in Surface::ALL {
            assert_eq!(load(&folder.0, surface), Ok(Some(preset(surface))));
        }
        let names = [
            "agents-first.json",
            "editor-first.json",
            "terminal-first.json",
        ];
        assert_eq!(folder.names(), names);
    }

    #[test]
    fn lo_que_no_vale_se_dice_y_no_se_pierde() {
        let folder = Folder::new("mal");
        let good = serde_json::to_string(&preset(SURFACE)).unwrap();
        folder.write(&good[..good.len() / 2]);
        assert_eq!(folder.problem(), "«archivo» no vale: está cortado");
        folder.write("");
        assert_eq!(folder.problem(), "«archivo» no vale: está cortado");
        folder.write("hola");
        let problem = folder.problem();
        let expected = "«archivo» no vale: no es JSON (línea 1, columna 1: «";
        assert!(problem.starts_with(expected), "{problem}");
        folder.write("a".repeat(MAX_BYTES as usize + 1));
        assert_eq!(folder.problem(), "«archivo» no vale: es demasiado grande");
        let version = |number: u32| format!("\"version\":{number}");
        let last = LayoutSpec::FORMAT_VERSION;
        let newer = good.replacen(&version(last), &version(last + 1), 1);
        assert_ne!(newer, good);
        folder.write(&newer);
        let problem = folder.problem();
        assert!(problem.contains("versión"), "{problem}");
        assert!(!problem.contains(" at line "), "{problem}");
        // Leer no toca nada, y guardar encima deja lo que había al lado.
        assert_eq!(folder.names(), ["terminal-first.json"]);
        save(&folder.0, SURFACE, &preset(SURFACE)).unwrap();
        assert_eq!(load(&folder.0, SURFACE), Ok(Some(preset(SURFACE))));
        let names = ["terminal-first.json", "terminal-first.json.bak"];
        assert_eq!(folder.names(), names);
        let kept = fs::read_to_string(folder.0.join(names[1])).unwrap();
        assert_eq!(kept, newer);
    }

    #[test]
    fn si_no_se_puede_escribir_se_dice_y_no_queda_nada_a_medias() {
        let folder = Folder::new("sitio");
        // Donde iría el archivo hay una carpeta, y donde iría su copia, otra.
        let names = ["terminal-first.json", "terminal-first.json.bak"];
        for name in names {
            fs::create_dir_all(folder.0.join(name).join("dentro")).unwrap();
        }
        let error = save(&folder.0, SURFACE, &preset(SURFACE)).unwrap_err();
        let error = error.to_string();
        assert!(error.starts_with("no se puede escribir «"), "{error}");
        assert_eq!(folder.names(), names);
        // Y donde iría la carpeta, un archivo.
        let below = folder.0.join("archivo");
        fs::write(&below, "").unwrap();
        assert!(save(&below, SURFACE, &preset(SURFACE)).is_err());
    }

    /// Lo que no se puede ni leer tampoco se pierde. Aquí es una carpeta, que no
    /// se puede leer como un archivo en ningún sistema.
    #[test]
    fn lo_que_no_se_puede_leer_se_deja_al_lado() {
        let folder = Folder::new("ilegible");
        let taken = folder.0.join("terminal-first.json");
        fs::create_dir_all(taken.join("dentro")).unwrap();
        let problem = folder.problem();
        assert!(
            problem.starts_with("no se puede leer «archivo»: "),
            "{problem}"
        );
        save(&folder.0, SURFACE, &preset(SURFACE)).unwrap();
        assert_eq!(load(&folder.0, SURFACE), Ok(Some(preset(SURFACE))));
        let kept = folder.0.join("terminal-first.json.bak").join("dentro");
        assert!(kept.is_dir());
    }

    /// La que más ocupa de las que admite [`LayoutSpec`]: casi todos los paneles en
    /// el último nivel, donde más se sangra, todos de una sesión, que es el tipo que más
    /// escribe, y con los números más largos.
    #[test]
    fn la_mas_grande_que_se_guarda_se_puede_leer() {
        let session = PanelKind::Session(SessionId::new(u64::MAX));
        let mut panels = (0..LayoutSpec::MAX_PANELS as u64)
            .map(|number| LayoutNode::panel(PanelId::new(u64::MAX - number), session));
        let axis = |level: usize| [Axis::Horizontal, Axis::Vertical][level % 2];
        // La raíz es el nivel 1, y los paneles del fondo cuelgan del penúltimo.
        let last = LayoutSpec::MAX_DEPTH - 1;
        let above: Vec<_> = panels.by_ref().take(last - 1).collect();
        let deepest = LayoutNode::split(axis(last), panels.map(|panel| (u16::MAX, panel)));
        let root = (1..last)
            .rev()
            .zip(above)
            .fold(deepest, |node, (level, panel)| {
                LayoutNode::split(axis(level), [(u16::MAX, panel), (u16::MAX, node)])
            });
        let layout = LayoutSpec::new(root).unwrap();
        let folder = Folder::new("grande");
        save(&folder.0, SURFACE, &layout).unwrap();
        assert_eq!(load(&folder.0, SURFACE), Ok(Some(layout)));
    }

    /// El turno, cogido por otra app.
    fn other_app(folder: &Folder) -> File {
        fs::create_dir_all(&folder.0).unwrap();
        let turn = File::create(folder.0.join(TURN_FILE)).unwrap();
        turn.lock().unwrap();
        turn
    }

    /// Comprueba que ese hilo espera: si no, acabaría en unos milisegundos.
    #[track_caller]
    fn assert_waits<T>(thread: &ScopedJoinHandle<T>) {
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(100) {
            assert!(!thread.is_finished(), "no espera a la otra app");
            thread::sleep(Duration::from_millis(1));
        }
    }

    /// Otra app, parada en el peor momento: ha quitado la que había y todavía no
    /// ha puesto la suya. En Windows un cambio de nombre se puede ver así.
    #[test]
    fn mientras_otra_app_cambia_una_no_se_lee() {
        let folder = Folder::new("turno-leer");
        save(&folder.0, SURFACE, &preset(SURFACE)).unwrap();
        let turn = other_app(&folder);
        let path = folder.0.join("terminal-first.json");
        let aside = folder.0.join("aparte");
        fs::rename(&path, &aside).unwrap();
        thread::scope(|scope| {
            let reader = scope.spawn(|| load(&folder.0, SURFACE));
            assert_waits(&reader);
            fs::rename(&aside, &path).unwrap();
            turn.unlock().unwrap();
            assert_eq!(reader.join().unwrap(), Ok(Some(preset(SURFACE))));
        });
    }

    /// Dos apps guardan encima de una que no se entiende. La otra la aparta y pone
    /// la suya: esta no puede apartar otra vez, porque se perdería la primera.
    #[test]
    fn mientras_otra_app_cambia_una_no_se_guarda() {
        let folder = Folder::new("turno-guardar");
        folder.write("la que no se entiende");
        let turn = other_app(&folder);
        let path = folder.0.join("terminal-first.json");
        let kept = folder.0.join("terminal-first.json.bak");
        thread::scope(|scope| {
            let writer = scope.spawn(|| save(&folder.0, SURFACE, &preset(SURFACE)));
            assert_waits(&writer);
            fs::rename(&path, &kept).unwrap();
            let other = serde_json::to_string(&preset(Surface::EditorFirst)).unwrap();
            folder.write(other);
            turn.unlock().unwrap();
            writer.join().unwrap().unwrap();
        });
        assert_eq!(load(&folder.0, SURFACE), Ok(Some(preset(SURFACE))));
        assert_eq!(fs::read_to_string(kept).unwrap(), "la que no se entiende");
    }

    /// Y si la otra no acaba nunca, se sigue sin ella.
    #[test]
    fn a_otra_app_atascada_no_se_le_espera_siempre() {
        let folder = Folder::new("atascada");
        let turn = other_app(&folder);
        save(&folder.0, SURFACE, &preset(SURFACE)).unwrap();
        assert_eq!(load(&folder.0, SURFACE), Ok(Some(preset(SURFACE))));
        drop(turn);
    }

    /// Dos apps guardando y otra leyendo, a la vez: siempre se lee una entera.
    #[test]
    fn dos_a_la_vez_no_se_estropean() {
        let folder = Folder::new("dos");
        save(&folder.0, SURFACE, &preset(SURFACE)).unwrap();
        thread::scope(|scope| {
            let writers = [Surface::EditorFirst, Surface::AgentsFirst].map(|which| {
                let folder = &folder.0;
                scope.spawn(move || {
                    for _ in 0..50 {
                        save(folder, SURFACE, &preset(which)).unwrap();
                    }
                })
            });
            while writers.iter().any(|writer| !writer.is_finished()) {
                assert!(load(&folder.0, SURFACE).unwrap().is_some());
            }
        });
        assert_eq!(folder.names(), ["terminal-first.json"]);
    }

    #[test]
    fn la_carpeta_va_junto_a_la_de_las_grabaciones() {
        let root = if cfg!(windows) { r"C:\u" } else { "/u" };
        let var = |name: &str| (name == "LOCALAPPDATA" || name == "HOME").then(|| root.into());
        let end: PathBuf = match Os::current() {
            Os::Windows => ["Termigod", "layouts"].iter().collect(),
            Os::Linux => ".local/state/termigod/layouts".into(),
            Os::MacOs => "Library/Application Support/Termigod/layouts".into(),
        };
        let expected = Path::new(root).join(end);
        assert_eq!(layouts_dir(Os::current(), var).unwrap(), expected);
        assert!(layouts_dir(Os::current(), |_| None).is_err());
    }
}
