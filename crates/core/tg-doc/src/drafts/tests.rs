use super::*;
use crate::testing::{TempDir, link_folder, names, open, unlink_folder};
use crate::{OnDisk, SaveError};

/// Una carpeta con archivos y, dentro, la de las copias.
struct Desk {
    folder: TempDir,
    drafts: Drafts,
}

impl Desk {
    fn new(label: &str) -> Self {
        let folder = TempDir::new(&format!("copias-{label}"));
        let drafts = Drafts::new(folder.path().join("datos").join("sin-guardar"));
        Self { folder, drafts }
    }

    fn kept(&self) -> Vec<String> {
        names(&self.drafts.folder)
    }

    /// La única que hay, recuperada.
    #[track_caller]
    fn recover(&self) -> Option<TextFile> {
        let list = self.drafts.list().unwrap();
        assert_eq!((list.drafts.len(), list.damaged.len()), (1, 0));
        self.drafts.recover(&list.drafts[0]).unwrap()
    }

    /// Lo que hay en la única que hay, para estropearlo.
    fn only(&self) -> PathBuf {
        let kept = self.kept();
        assert_eq!(kept.len(), 1, "{kept:?}");
        self.drafts.folder.join(&kept[0])
    }
}

#[test]
fn se_recupera_lo_que_habia_escrito_y_se_puede_guardar() {
    let desk = Desk::new("ida");
    assert_eq!(desk.drafts.list(), Ok(DraftList::default()));
    // Mirar no crea la carpeta.
    assert!(!desk.drafts.folder.exists());
    let path = desk.folder.file("a.txt", b"\xEF\xBB\xBFuna\r\n");
    let (document, _) = open(&path);
    // Con saltos mezclados, que solo se igualan al guardar, y letras de varios bytes.
    let text = "una\r\nñ 😀\n\n{\"json\": 1}\n";
    desk.drafts.keep(&document, "de antes").unwrap();
    desk.drafts.keep(&document, text).unwrap();
    let list = desk.drafts.list().unwrap();
    assert_eq!(list.drafts.len(), 1);
    assert_eq!(list.drafts[0].path, path);
    let mut file = desk.recover().unwrap();
    assert_eq!(file.text, text);
    assert_eq!(file.document, document);
    assert_eq!(file.document.save(&file.text), Ok(Vec::new()));
    assert_eq!(
        fs::read(&path).unwrap(),
        "\u{feff}una\r\nñ 😀\r\n\r\n{\"json\": 1}\r\n".as_bytes()
    );
    desk.drafts.discard(&file.document).unwrap();
    assert!(desk.kept().is_empty());
    // Descartar una que no está ya está hecho.
    desk.drafts.discard(&file.document).unwrap();
}

#[test]
fn si_se_guardo_y_la_app_murio_antes_de_borrarla_no_se_ofrece() {
    let desk = Desk::new("guardada");
    let path = desk.folder.file("a.txt", "una\r\n");
    let (document, _) = open(&path);
    desk.drafts.keep(&document, "dos\n").unwrap();
    document.clone().save("dos\n").unwrap();
    assert_eq!(desk.recover(), None);
    assert!(desk.kept().is_empty());
}

#[test]
fn si_el_archivo_ha_cambiado_entretanto_se_nota() {
    let desk = Desk::new("cambiado");
    let path = desk.folder.file("a.txt", "una");
    let (document, _) = open(&path);
    desk.drafts.keep(&document, "mía").unwrap();
    fs::write(&path, "de otro").unwrap();
    let mut file = desk.recover().unwrap();
    assert_eq!(file.text, "mía");
    assert_eq!(file.document.check(), Ok(OnDisk::Changed));
    let saved = file.document.save(&file.text);
    assert!(matches!(saved, Err(SaveError::Changed { .. })), "{saved:?}");
    // Y si lo han borrado, se puede volver a crear.
    fs::remove_file(&path).unwrap();
    let mut file = desk.recover().unwrap();
    assert_eq!(file.document.check(), Ok(OnDisk::Gone));
    assert_eq!(file.document.recreate(&file.text), Ok(()));
    assert_eq!(fs::read(&path).unwrap(), "mía".as_bytes());
}

#[test]
fn dos_archivos_que_se_llaman_igual_no_se_pisan() {
    let desk = Desk::new("igual");
    let mut documents = Vec::new();
    for folder in ["una", "otra"] {
        fs::create_dir(desk.folder.path().join(folder)).unwrap();
        let path = desk.folder.file(&format!("{folder}/main.rs"), folder);
        let (document, _) = open(&path);
        desk.drafts
            .keep(&document, &format!("{folder} sin guardar"))
            .unwrap();
        documents.push(document);
    }
    // El nombre no lleva nada de la ruta: solo letras y números.
    for name in desk.kept() {
        let hash = name.strip_suffix(SUFFIX).unwrap();
        assert_eq!(hash.len(), 64, "{name}");
        assert!(hash.bytes().all(|byte| byte.is_ascii_hexdigit()), "{name}");
    }
    let list = desk.drafts.list().unwrap();
    // Por orden de ruta.
    let texts: Vec<_> = list
        .drafts
        .iter()
        .map(|draft| desk.drafts.recover(draft).unwrap().unwrap().text)
        .collect();
    assert_eq!(texts, ["otra sin guardar", "una sin guardar"]);
    desk.drafts.discard(&documents[0]).unwrap();
    assert_eq!(desk.recover().unwrap().text, "otra sin guardar");
}

#[test]
fn un_archivo_tiene_una_sola_copia_se_llegue_por_donde_se_llegue() {
    let desk = Desk::new("otro-camino");
    let folder = desk.folder.path().join("carpeta");
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("a.txt"), "una").unwrap();
    let link = desk.folder.path().join("enlace");
    link_folder(&folder, &link);
    let (straight, _) = open(&folder.join("a.txt"));
    let (mut around, _) = open(&link.join("a.txt"));
    desk.drafts.keep(&straight, "dos").unwrap();
    desk.drafts.keep(&around, "tres").unwrap();
    // La última, con la ruta por la que se abrió.
    let file = desk.recover().unwrap();
    assert_eq!(file.document.path(), link.join("a.txt"));
    assert_eq!(around.save(&file.text), Ok(Vec::new()));
    assert_eq!(fs::read(folder.join("a.txt")).unwrap(), b"tres");
    assert_eq!(names(&folder), ["a.txt"]);
    desk.drafts.discard(&straight).unwrap();
    assert!(desk.kept().is_empty());
    unlink_folder(&link);
}

#[test]
fn al_abrir_un_archivo_se_encuentra_su_copia_se_llegue_por_donde_se_llegue() {
    let desk = Desk::new("la-suya");
    let folder = desk.folder.path().join("carpeta");
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("a.txt"), "una").unwrap();
    fs::write(folder.join("b.txt"), "una").unwrap();
    let link = desk.folder.path().join("enlace");
    link_folder(&folder, &link);
    let (around, _) = open(&link.join("a.txt"));
    // Ni con la carpeta sin crear ni con la de otro archivo.
    assert_eq!(desk.drafts.of(&around), Ok(None));
    let (other, _) = open(&folder.join("b.txt"));
    desk.drafts.keep(&other, "de b").unwrap();
    assert_eq!(desk.drafts.of(&around), Ok(None));

    desk.drafts.keep(&around, "dos").unwrap();
    // Por su carpeta de verdad y, donde da igual, con otras mayúsculas.
    let mut ways = vec![folder.join("a.txt")];
    if cfg!(windows) {
        ways.push(folder.join("A.TXT"));
    }
    for way in ways {
        let (document, _) = open(&way);
        let draft = desk.drafts.of(&document).unwrap().unwrap();
        // Lleva la ruta con la que se abrió la otra vez: comparándolas no se encontraría.
        assert_eq!(draft.path, link.join("a.txt"));
        assert_eq!(desk.drafts.recover(&draft).unwrap().unwrap().text, "dos");
    }

    // Una que no se entiende no es que no haya: `keep` la quitaría.
    let place = desk.drafts.place(&around);
    fs::write(&place, "contraseña1234").unwrap();
    let damaged = DraftError::Damaged { path: place };
    assert_eq!(desk.drafts.of(&around), Err(damaged));
    unlink_folder(&link);
}

#[test]
fn si_no_se_puede_mirar_el_archivo_se_recupera_y_la_copia_se_queda() {
    let desk = Desk::new("sin-mirar");
    let folder = desk.folder.path().join("carpeta");
    fs::create_dir(&folder).unwrap();
    let path = desk.folder.file("carpeta/a.txt", "una");
    let (document, _) = open(&path);
    desk.drafts.keep(&document, "dos").unwrap();
    // Lo tiene otro programa o, en los demás sistemas, falta permiso para llegar a él.
    #[cfg(windows)]
    let other = crate::testing::other_program(&path, crate::testing::share::NOTHING);
    #[cfg(unix)]
    let set_mode = |mode| {
        let mode = std::os::unix::fs::PermissionsExt::from_mode(mode);
        fs::set_permissions(&folder, mode).unwrap();
    };
    #[cfg(unix)]
    set_mode(0o000);
    let is_hidden = fs::read(&path).is_err();
    let recovered = desk.recover();
    #[cfg(windows)]
    drop(other);
    #[cfg(unix)]
    set_mode(0o700);
    // El administrador de Linux llega a todo: entonces se comprueba solo que se recupera.
    assert!(is_hidden || cfg!(unix));
    assert_eq!(recovered.unwrap().text, "dos");
    assert_eq!(desk.kept().len(), 1);
}

#[cfg(windows)]
#[test]
fn si_otro_programa_mira_la_copia_se_espera_y_si_no_la_suelta_se_dice() {
    use crate::testing::{other_program, share, while_held};

    let desk = Desk::new("mirada");
    let path = desk.folder.file("a.txt", "una");
    let (document, _) = open(&path);
    desk.drafts.keep(&document, "dos").unwrap();
    let kept = desk.only();
    while_held(&kept, || desk.drafts.keep(&document, "tres")).unwrap();
    assert_eq!(desk.recover().unwrap().text, "tres");
    // 32 es que la tiene otro, y no que falte permiso.
    let other = other_program(&kept, share::READ | share::WRITE);
    let error = desk.drafts.keep(&document, "cuatro").unwrap_err();
    assert!(error.to_string().contains("(os error 32)"), "{error}");
    drop(other);
    assert_eq!(desk.recover().unwrap().text, "tres");
    assert_eq!(desk.kept().len(), 1);
}

#[test]
fn una_ruta_que_no_es_texto_tambien_vale() {
    #[cfg(unix)]
    let name: std::ffi::OsString = std::os::unix::ffi::OsStringExt::from_vec(b"a\xFF.txt".to_vec());
    #[cfg(windows)]
    let name: std::ffi::OsString = std::os::windows::ffi::OsStringExt::from_wide(&[0x61, 0xD800]);
    let desk = Desk::new("rara");
    let path = desk.folder.path().join(name);
    if let Err(error) = fs::write(&path, "una") {
        // macOS no admite un nombre así.
        if cfg!(target_os = "macos") {
            return;
        }
        panic!("{error}");
    }
    let (document, _) = open(&path);
    desk.drafts.keep(&document, "dos").unwrap();
    assert_eq!(desk.drafts.list().unwrap().drafts[0].path, path);
    let mut file = desk.recover().unwrap();
    assert_eq!(file.document, document);
    file.document.save(&file.text).unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"dos");
}

#[test]
fn una_danada_se_dice_y_no_se_borra() {
    let desk = Desk::new("danada");
    let path = desk.folder.file("a.txt", "una");
    let (document, _) = open(&path);
    desk.drafts.keep(&document, "contraseña1234").unwrap();
    let kept = desk.only();
    let good = fs::read(&kept).unwrap();
    let header = good.iter().position(|byte| *byte == b'\n').unwrap();
    let text = String::from_utf8(good.clone()).unwrap();
    let newer = text.replacen("\"version\":1", "\"version\":2", 1);
    assert_ne!(newer, text);
    let damaged = [
        // Cortada en la línea de delante, sin ella y vacía.
        good[..header / 2].to_vec(),
        "contraseña1234\n".as_bytes().to_vec(),
        "\"contraseña1234\"\n".as_bytes().to_vec(),
        Vec::new(),
        newer.into_bytes(),
    ];
    for bytes in damaged {
        fs::write(&kept, &bytes).unwrap();
        let list = desk.drafts.list().unwrap();
        assert_eq!(list.drafts, []);
        assert_eq!(list.damaged, std::slice::from_ref(&kept));
        assert_eq!(fs::read(&kept).unwrap(), bytes);
    }
    // Con la línea de delante bien y el texto cortado, o con algo de más, se nota al recuperarla.
    fs::write(&kept, &good).unwrap();
    let draft = desk.drafts.list().unwrap().drafts.remove(0);
    let mut longer = good.clone();
    longer.push(b'x');
    let mut not_text = good.clone();
    *not_text.last_mut().unwrap() = 0xFF;
    for bytes in [good[..good.len() - 1].to_vec(), longer, not_text] {
        fs::write(&kept, &bytes).unwrap();
        let error = desk.drafts.recover(&draft).unwrap_err();
        assert_eq!(error, DraftError::Damaged { path: kept.clone() });
        let said = format!("{error} {error:?} {draft:?}");
        assert!(!said.contains("contraseña"), "{said}");
        assert_eq!(fs::read(&kept).unwrap(), bytes);
    }
}

#[test]
fn con_otro_nombre_no_es_la_de_ese_archivo() {
    let desk = Desk::new("nombre");
    let path = desk.folder.file("a.txt", "una");
    let (document, _) = open(&path);
    desk.drafts.keep(&document, "dos").unwrap();
    let copy = desk.drafts.folder.join(format!("copia{SUFFIX}"));
    fs::copy(desk.only(), &copy).unwrap();
    // Lo que no acaba como las copias no lo es, ni lo que se deja a medias.
    fs::write(desk.drafts.folder.join("notas.txt"), "").unwrap();
    fs::write(desk.drafts.folder.join(".termigod-1-1.tmp"), "").unwrap();
    let list = desk.drafts.list().unwrap();
    assert_eq!(list.drafts.len(), 1);
    assert_eq!(list.damaged, [copy]);
}

#[test]
fn si_no_se_puede_guardar_se_dice_y_sigue_la_de_antes() {
    let desk = Desk::new("no-se-puede");
    let path = desk.folder.file("a.txt", "una");
    let (document, _) = open(&path);
    // Donde tendría que ir la carpeta hay un archivo.
    let drafts = Drafts::new(desk.folder.file("datos.txt", ""));
    let error = drafts.keep(&document, "contraseña1234").unwrap_err();
    assert!(matches!(error, DraftError::NotKept { .. }), "{error:?}");
    let said = format!("{error} {error:?}");
    assert!(!said.contains("contraseña"), "{said}");
    assert!(said.contains("a.txt"), "{said}");
    // Y donde tendría que ir la copia, una carpeta con algo dentro.
    let place = desk.drafts.place(&document);
    fs::create_dir_all(place.join("dentro")).unwrap();
    assert!(desk.drafts.keep(&document, "dos").is_err());
    assert!(desk.drafts.discard(&document).is_err());
    assert_eq!(desk.kept().len(), 1);
    assert_eq!(desk.drafts.list().unwrap().damaged, [place]);
}

#[test]
fn una_que_ya_no_esta_no_se_recupera() {
    let desk = Desk::new("ya-no");
    let path = desk.folder.file("a.txt", "una");
    let (document, _) = open(&path);
    desk.drafts.keep(&document, "dos").unwrap();
    let draft = desk.drafts.list().unwrap().drafts.remove(0);
    desk.drafts.discard(&document).unwrap();
    let error = desk.drafts.recover(&draft).unwrap_err();
    assert!(matches!(error, DraftError::Unreachable { .. }), "{error:?}");
}

#[cfg(unix)]
#[test]
fn solo_las_lee_su_dueno() {
    use std::os::unix::fs::MetadataExt;

    let desk = Desk::new("privadas");
    let path = desk.folder.file("a.txt", "una");
    let (document, _) = open(&path);
    desk.drafts.keep(&document, "dos").unwrap();
    let mode = |path: &Path| fs::metadata(path).unwrap().mode() & 0o777;
    assert_eq!(mode(&desk.only()), 0o600);
    assert_eq!(mode(&desk.drafts.folder), 0o700);
    assert_eq!(mode(&desk.folder.path().join("datos")), 0o700);
}
