use std::fs::File;
use std::thread::ScopedJoinHandle;
use std::time::Instant;

use super::*;
use crate::testing::TempDir;

const NAME: &str = "notes.json";
const KEPT: &str = "notes.json.bak";

/// Algo con su versión, como lo que guardará quien use esto.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Notes {
    version: Version<1, 2>,
    notes: Vec<String>,
}

fn notes(text: &str) -> Notes {
    Notes {
        version: Version::default(),
        notes: vec![text.to_owned()],
    }
}

/// Una carpeta donde guardar, que todavía no existe.
struct Folder {
    path: PathBuf,
    _parent: TempDir,
}

impl Folder {
    fn new(label: &str) -> Self {
        let parent = TempDir::new(&format!("guardar-{label}"));
        Self {
            path: parent.path().join("a").join("b"),
            _parent: parent,
        }
    }

    fn file(&self, name: &str) -> PathBuf {
        self.path.join(name)
    }

    /// Escribe un archivo sin pasar por `save`.
    fn write(&self, name: &str, text: impl AsRef<[u8]>) {
        fs::create_dir_all(&self.path).unwrap();
        fs::write(self.file(name), text).unwrap();
    }

    fn text(&self, name: &str) -> String {
        fs::read_to_string(self.file(name)).unwrap()
    }

    fn save(&self, text: &str) -> Result<(), StoreError> {
        save(&self.path, NAME, &notes(text))
    }

    fn load(&self) -> Result<Option<Notes>, StoreError> {
        load(&self.path, NAME)
    }

    #[track_caller]
    fn assert_has(&self, text: &str) {
        assert_eq!(self.load(), Ok(Some(notes(text))));
    }

    /// Los archivos que hay, menos el del turno, que está siempre que se haya guardado algo.
    fn names(&self) -> Vec<String> {
        let files = fs::read_dir(&self.path).unwrap();
        let names = files.map(|file| file.unwrap().file_name().into_string().unwrap());
        let mut names: Vec<_> = names.filter(|name| name != TURN_FILE).collect();
        names.sort();
        names
    }

    /// Lo que se dice de lo que hay, sin la ruta.
    fn problem(&self) -> String {
        let error = self.load().unwrap_err().to_string();
        error.replace(&self.file(NAME).display().to_string(), "archivo")
    }

    /// El turno, cogido por otra app.
    fn other_app(&self) -> File {
        fs::create_dir_all(&self.path).unwrap();
        let turn = File::create(self.file(TURN_FILE)).unwrap();
        turn.lock().unwrap();
        turn
    }
}

/// Comprueba que ese hilo espera: si no, acabaría en unos milisegundos.
#[track_caller]
fn assert_waits<T>(thread: &ScopedJoinHandle<T>) {
    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(100) {
        assert!(!thread.is_finished(), "no espera al otro");
        thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn se_lee_lo_que_se_guarda() {
    let folder = Folder::new("ida");
    assert_eq!(folder.load(), Ok(None));
    // Leer no crea nada, ni la carpeta.
    assert!(!folder.path.exists());
    folder.save("una").unwrap();
    folder.assert_has("una");
    folder.save("otra").unwrap();
    folder.assert_has("otra");
    // Otro archivo de la misma carpeta va aparte, y puede ser de otro tipo.
    save(&folder.path, "count.json", &7).unwrap();
    assert_eq!(load(&folder.path, "count.json"), Ok(Some(7)));
    folder.assert_has("otra");
    assert_eq!(folder.names(), ["count.json", NAME]);
    // Se puede leer a mano, y acaba en un salto de línea.
    let text = folder.text(NAME);
    assert_eq!(
        text,
        "{\n  \"version\": 2,\n  \"notes\": [\n    \"otra\"\n  ]\n}\n"
    );
}

#[test]
fn lo_que_no_se_entiende_se_dice_y_al_guardar_se_queda_al_lado() {
    let folder = Folder::new("mal");
    let good = serde_json::to_string(&notes("una")).unwrap();
    let too_big = "a".repeat(MAX_BYTES as usize + 1);
    for (text, expected) in [
        (&good[..good.len() / 2], "«archivo» no vale: está cortado"),
        ("", "«archivo» no vale: está cortado"),
        (
            "hola",
            "«archivo» no vale: no es JSON (línea 1, columna 1: «",
        ),
        (&too_big, "«archivo» no vale: es demasiado grande"),
        (
            "{\"version\": 2,\n\"notes\": 7}",
            "«archivo» no vale: línea 2, columna 10: «",
        ),
    ] {
        folder.write(NAME, text);
        let problem = folder.problem();
        assert!(problem.starts_with(expected), "{problem}");
        assert!(!problem.contains(" at line "), "{problem}");
        assert!(matches!(folder.load(), Err(StoreError::Invalid { .. })));
        // Leer no toca nada, y guardar encima deja lo que había al lado.
        assert_eq!(folder.text(NAME), text);
        folder.save("nueva").unwrap();
        folder.assert_has("nueva");
        assert_eq!(folder.text(KEPT), text);
        assert_eq!(folder.names(), [NAME, KEPT]);
    }
    // Lo que sí se entiende se sustituye, y la copia sigue siendo la de antes.
    let kept = folder.text(KEPT);
    folder.save("otra").unwrap();
    folder.assert_has("otra");
    assert_eq!(folder.text(KEPT), kept);
}

/// Se dice por su versión, y no por la primera cosa rara que lleve, porque va delante.
#[test]
fn lo_de_una_version_mas_nueva_no_se_lee_a_medias() {
    let folder = Folder::new("version");
    for version in [0, 3, u32::MAX] {
        let text = format!("{{\"version\": {version}, \"notes\": {{}}, \"more\": 1}}");
        folder.write(NAME, &text);
        let expected = format!(
            "es de la versión {version}, y esta versión de Termigod solo entiende de la 1 a la 2"
        );
        let problem = folder.problem();
        assert!(problem.contains(&expected), "{problem}");
        folder.save("nueva").unwrap();
        folder.assert_has("nueva");
        assert_eq!(folder.text(KEPT), text);
    }
    // Una anterior que se entiende se lee, se sabe cuál era y se guarda con la de ahora.
    folder.write(NAME, "{\"version\": 1, \"notes\": []}");
    let old = folder.load().unwrap().unwrap();
    assert_eq!(old.version.found(), 1);
    save(&folder.path, NAME, &old).unwrap();
    assert_eq!(folder.load().unwrap().unwrap().version, Version::default());
}

#[test]
fn si_no_se_puede_escribir_se_dice_y_no_queda_nada_a_medias() {
    let folder = Folder::new("sitio");
    // Donde iría el archivo hay una carpeta, y donde iría su copia, otra.
    for name in [NAME, KEPT] {
        fs::create_dir_all(folder.file(name).join("dentro")).unwrap();
    }
    let error = folder.save("una").unwrap_err();
    assert!(matches!(error, StoreError::NotSaved { .. }));
    assert!(error.to_string().starts_with("no se puede escribir «"));
    assert_eq!(folder.names(), [NAME, KEPT]);
    // Y donde iría la carpeta, un archivo.
    folder.write("archivo", "");
    assert!(save(&folder.file("archivo"), NAME, &notes("una")).is_err());
}

/// Lo que no es un archivo no se va a poder leer nunca: se aparta, y tampoco se pierde.
#[test]
fn una_carpeta_en_su_sitio_se_deja_al_lado() {
    let folder = Folder::new("ilegible");
    fs::create_dir_all(folder.file(NAME).join("dentro")).unwrap();
    let error = folder.load().unwrap_err();
    assert!(matches!(error, StoreError::Unreadable { .. }), "{error}");
    let path = folder.file(NAME).display().to_string();
    let problem = error.to_string().replace(&path, "archivo");
    let expected = "no se puede leer «archivo»: ";
    assert!(problem.starts_with(expected), "{problem}");
    folder.save("una").unwrap();
    folder.assert_has("una");
    assert!(folder.file(KEPT).join("dentro").is_dir());
}

#[test]
fn en_windows_se_insiste_si_no_dan_permiso() {
    let denied = || io::Error::from(io::ErrorKind::PermissionDenied);
    let mut left = 3;
    let done = insist(|| {
        left -= 1;
        if left > 0 { Err(denied()) } else { Ok(()) }
    });
    assert_eq!((done.is_ok(), left == 0), (cfg!(windows), cfg!(windows)));
    // No para siempre.
    assert!(insist(|| Err::<(), _>(denied())).is_err());
}

/// Un antivirus, o una copia de seguridad, tiene abierto el archivo sin compartirlo. El error no
/// es el de los permisos, y sin esperar daba el bueno por ilegible.
#[cfg(windows)]
#[test]
fn a_un_programa_que_lo_tiene_abierto_un_momento_se_le_espera() {
    use std::os::windows::fs::OpenOptionsExt;

    let folder = Folder::new("en-uso");
    folder.write(NAME, "lo que no se entiende");
    folder.save("una").unwrap();
    let hold = || {
        let mut options = File::options();
        options.read(true).share_mode(0);
        options.open(folder.file(NAME)).unwrap()
    };
    thread::scope(|scope| {
        let other = hold();
        let reader = scope.spawn(|| folder.load());
        assert_waits(&reader);
        drop(other);
        assert_eq!(reader.join().unwrap(), Ok(Some(notes("una"))));

        let other = hold();
        let writer = scope.spawn(|| folder.save("dos"));
        assert_waits(&writer);
        drop(other);
        writer.join().unwrap().unwrap();
    });
    folder.assert_has("dos");
    // El bueno no ha ocupado el sitio de la copia.
    assert_eq!(folder.text(KEPT), "lo que no se entiende");
}

/// Si sigue sin dejarse leer puede ser uno bueno. Apartarlo pondría lo mismo que se va a
/// sustituir donde estaba lo de una versión más nueva.
#[test]
fn uno_que_sigue_sin_dejarse_leer_no_se_toca_ni_ocupa_la_copia() {
    let folder = Folder::new("retenido");
    let newer = "{\"version\": 3, \"other\": []}";
    folder.write(NAME, newer);
    folder.save("una").unwrap();
    let path = folder.file(NAME);
    // Otro programa lo tiene abierto sin compartirlo durante todo lo que se espera.
    #[cfg(windows)]
    let other = {
        use std::os::windows::fs::OpenOptionsExt;
        let mut options = File::options();
        options.read(true).share_mode(0).open(&path).unwrap()
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();
        if File::open(&path).is_ok() {
            // Al administrador no se le niega nada.
            return;
        }
    }
    let error = folder.load().unwrap_err();
    assert!(matches!(error, StoreError::Unreadable { .. }), "{error}");
    let error = folder.save("dos").unwrap_err();
    assert!(matches!(error, StoreError::NotSaved { .. }), "{error}");
    #[cfg(windows)]
    drop(other);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    }
    assert_eq!(folder.text(KEPT), newer);
    folder.assert_has("una");
    assert_eq!(folder.names(), [NAME, KEPT]);
    folder.save("dos").unwrap();
    folder.assert_has("dos");
    assert_eq!(folder.text(KEPT), newer);
}

/// Los dos códigos con los que Windows dice que lo tiene otro. En los demás sistemas son otra
/// cosa, y no se repite.
#[test]
fn en_windows_se_insiste_si_lo_tiene_otro_programa() {
    for code in [32, 33] {
        let mut tries = 0;
        let done = insist(|| {
            tries += 1;
            let is_free = tries == 3;
            is_free
                .then_some(())
                .ok_or(io::Error::from_raw_os_error(code))
        });
        assert_eq!(done.is_ok(), cfg!(windows), "{code}");
    }
}

/// Una app que murió con el mismo número de proceso dejó los suyos. No son de esta, y tampoco
/// pueden impedirle guardar.
#[test]
fn lo_que_dejo_a_medias_otra_app_no_estorba() {
    let folder = Folder::new("restos");
    let process = std::process::id();
    let left: Vec<_> = (0..300)
        .map(|number| format!("notes.{process}-{number}.tmp"))
        .collect();
    for name in &left {
        folder.write(name, "a medias");
    }
    folder.save("una").unwrap();
    folder.assert_has("una");
    assert_eq!(folder.names().len(), left.len() + 1);
    assert!(left.iter().all(|name| folder.text(name) == "a medias"));
}

/// Guardarlo sería cambiar uno bueno por otro que la próxima vez no se entiende.
#[test]
fn lo_que_no_se_podria_leer_no_se_guarda() {
    let folder = Folder::new("ida-sin-vuelta");
    folder.save("una").unwrap();
    let error = folder.save(&"a".repeat(MAX_BYTES as usize)).unwrap_err();
    assert!(
        error.to_string().ends_with("es demasiado grande"),
        "{error}"
    );
    folder.assert_has("una");
    // Un número que JSON no tiene.
    save(&folder.path, "number.json", &1.5).unwrap();
    assert!(save(&folder.path, "number.json", &f64::NAN).is_err());
    assert_eq!(load(&folder.path, "number.json"), Ok(Some(1.5)));
    assert_eq!(folder.names(), [NAME, "number.json"]);
}

/// Entre apartar el que no se entiende y poner el nuevo no hay un hueco: si la app muriera ahí,
/// la vez siguiente parecería que no se ha guardado nunca.
#[test]
fn al_apartar_uno_sigue_en_su_sitio() {
    let folder = Folder::new("apartar");
    let [path, temporary, kept] = [NAME, "aparte.tmp", KEPT].map(|name| folder.file(name));
    folder.write(NAME, "lo que no se entiende");
    folder.write(KEPT, "la copia de antes");
    // La segunda vez, después de morir justo ahí, ya son el mismo.
    for _ in 0..2 {
        set_aside(&path, &temporary, &kept).unwrap();
        assert_eq!(folder.text(NAME), "lo que no se entiende");
        assert_eq!(folder.text(KEPT), "lo que no se entiende");
        assert_eq!(folder.names(), [NAME, KEPT]);
    }
    folder.save("una").unwrap();
    folder.assert_has("una");
    assert_eq!(folder.text(KEPT), "lo que no se entiende");
}

/// No llegar hasta la carpeta no es que no haya nada guardado: al volver, guardar encima lo
/// sustituiría sin copia.
#[cfg(windows)]
#[test]
fn una_unidad_que_no_esta_no_es_que_no_haya_nada() {
    // Una letra que no use esta máquina. Si las usa todas, no hay qué probar.
    let mut roots = ('D'..='Z').map(|letter| PathBuf::from(format!(r"{letter}:\")));
    let is_absent = |root: &PathBuf| {
        fs::metadata(root).is_err_and(|error| error.kind() == io::ErrorKind::NotFound)
    };
    let Some(root) = roots.find(is_absent) else {
        return;
    };
    let error = load::<Notes>(&root.join("datos"), NAME).unwrap_err();
    assert!(matches!(error, StoreError::Unreadable { .. }), "{error}");
}

/// Dentro van carpetas y nombres de tareas.
#[cfg(unix)]
#[test]
fn ningun_otro_usuario_lo_puede_leer() {
    use std::os::unix::fs::PermissionsExt;

    let folder = Folder::new("permisos");
    folder.save("una").unwrap();
    let others = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o077;
    for name in [NAME, TURN_FILE] {
        assert_eq!(others(&folder.file(name)), 0, "{name}");
    }
    // También la carpeta, y la de encima, que tampoco estaba.
    assert_eq!(others(&folder.path), 0);
    assert_eq!(others(folder.path.parent().unwrap()), 0);
    // Uno que se podía leer deja de poderse al guardarlo.
    fs::set_permissions(folder.file(NAME), fs::Permissions::from_mode(0o644)).unwrap();
    folder.save("dos").unwrap();
    assert_eq!(others(&folder.file(NAME)), 0);
}

/// Otra app, parada en el peor momento: ha quitado el que había y todavía no
/// ha puesto el suyo. En Windows un cambio de nombre se puede ver así.
#[test]
fn mientras_otra_app_cambia_uno_no_se_lee() {
    let folder = Folder::new("turno-leer");
    folder.save("una").unwrap();
    let turn = folder.other_app();
    fs::rename(folder.file(NAME), folder.file("aparte")).unwrap();
    thread::scope(|scope| {
        let reader = scope.spawn(|| folder.load());
        assert_waits(&reader);
        fs::rename(folder.file("aparte"), folder.file(NAME)).unwrap();
        turn.unlock().unwrap();
        assert_eq!(reader.join().unwrap(), Ok(Some(notes("una"))));
    });
}

/// Dos apps guardan encima de uno que no se entiende. La otra lo aparta y pone
/// el suyo: esta no puede apartar otra vez, porque se perdería el primero.
#[test]
fn mientras_otra_app_cambia_uno_no_se_guarda() {
    let folder = Folder::new("turno-guardar");
    folder.write(NAME, "lo que no se entiende");
    let turn = folder.other_app();
    thread::scope(|scope| {
        let writer = scope.spawn(|| folder.save("esta"));
        assert_waits(&writer);
        fs::rename(folder.file(NAME), folder.file(KEPT)).unwrap();
        folder.write(NAME, serde_json::to_string(&notes("otra")).unwrap());
        turn.unlock().unwrap();
        writer.join().unwrap().unwrap();
    });
    folder.assert_has("esta");
    assert_eq!(folder.text(KEPT), "lo que no se entiende");
}

/// Quien guarda espera también a quien solo está leyendo.
#[test]
fn mientras_otra_app_lee_uno_no_se_guarda() {
    let folder = Folder::new("turno-de-lectura");
    folder.save("una").unwrap();
    let turn = File::open(folder.file(TURN_FILE)).unwrap();
    turn.lock_shared().unwrap();
    thread::scope(|scope| {
        let writer = scope.spawn(|| folder.save("dos"));
        assert_waits(&writer);
        folder.assert_has("una");
        turn.unlock().unwrap();
        writer.join().unwrap().unwrap();
    });
    folder.assert_has("dos");
}

/// El turno se tiene mientras se mira el que había, y no mientras se escribe el nuevo ni
/// mientras se entiende lo leído, que es lo que puede tardar.
#[test]
fn el_turno_dura_lo_justo() {
    use std::cell::RefCell;

    thread_local! {
        static TURN: RefCell<PathBuf> = RefCell::default();
        /// Si lo tenía alguien, cada vez que se lee un valor.
        static TAKEN: RefCell<Vec<bool>> = RefCell::default();
    }
    #[derive(Debug, Serialize)]
    struct Spy;
    impl<'de> Deserialize<'de> for Spy {
        fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
            let turn = TURN.with_borrow(|path| File::open(path));
            let is_taken = turn.is_ok_and(|turn| turn.try_lock().is_err());
            TAKEN.with_borrow_mut(|taken| taken.push(is_taken));
            <()>::deserialize(deserializer).map(|()| Self)
        }
    }

    let folder = Folder::new("turno-justo");
    TURN.set(folder.file(TURN_FILE));
    save(&folder.path, NAME, &Spy).unwrap();
    // Antes de escribir se comprueba que se podrá leer.
    assert_eq!(TAKEN.take(), [false]);
    save(&folder.path, NAME, &Spy).unwrap();
    assert_eq!(TAKEN.take(), [false, true]);
    load::<Spy>(&folder.path, NAME).unwrap().unwrap();
    assert_eq!(TAKEN.take(), [false]);
}

/// Y si la otra no acaba nunca, se sigue sin ella.
#[test]
fn a_otra_app_atascada_no_se_le_espera_siempre() {
    let folder = Folder::new("atascada");
    let turn = folder.other_app();
    folder.save("una").unwrap();
    folder.assert_has("una");
    drop(turn);
}

/// Dos apps guardando y otra leyendo, a la vez: siempre se lee uno entero.
#[test]
fn dos_a_la_vez_no_se_estropean() {
    let folder = Folder::new("dos");
    folder.save("una").unwrap();
    thread::scope(|scope| {
        let writers = ["dos", "tres"].map(|text| {
            let folder = &folder;
            scope.spawn(move || {
                for _ in 0..50 {
                    folder.save(text).unwrap();
                }
            })
        });
        while writers.iter().any(|writer| !writer.is_finished()) {
            assert!(folder.load().unwrap().is_some());
        }
    });
    assert_eq!(folder.names(), [NAME]);
}
