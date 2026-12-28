use std::fs;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

use super::*;
use crate::testing::{
    Random, TempDir, link_folder, make_old, names, open, read_while_replaced, symlink,
    unlink_folder,
};

/// Los pasos en los que se nota si otro cambia el archivo.
const BEFORE: [Step; 3] = [Step::Checked, Step::Created, Step::Written];
const STEPS: [Step; 4] = [Step::Checked, Step::Created, Step::Written, Step::Ready];

fn changed(path: &Path) -> SaveError {
    SaveError::Changed {
        path: path.to_owned(),
    }
}

fn gone(path: &Path) -> SaveError {
    SaveError::Gone {
        path: path.to_owned(),
    }
}

#[test]
fn abrir_y_guardar_sin_tocar_nada_no_escribe_ni_un_byte() {
    let folder = TempDir::new("igual");
    let cases: [(&str, &[u8]); 7] = [
        ("vacio", b""),
        ("lf", b"una\ndos\n"),
        ("crlf", b"una\r\ndos\r\n"),
        ("mezclados", b"una\r\ndos\ntres\r\n"),
        ("sin-el-ultimo", b"una\r\ndos"),
        ("con-marca", b"\xEF\xBB\xBFuna\r\n"),
        ("solo-marca", b"\xEF\xBB\xBF"),
    ];
    for (name, bytes) in cases {
        let path = folder.file(name, bytes);
        let then = make_old(&path);
        let (mut document, text) = open(&path);
        assert_eq!(document.save(&text), Ok(Vec::new()), "{name}");
        assert_eq!(fs::read(&path).unwrap(), bytes, "{name}");
        // No se ha vuelto a escribir lo mismo: tiene la fecha que tenía.
        assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), then);
    }
    assert_eq!(folder.names().len(), cases.len());
}

#[test]
fn se_guarda_lo_cambiado_y_se_puede_seguir() {
    let folder = TempDir::new("cambiado");
    let path = folder.file("a.txt", b"\xEF\xBB\xBFuna\r\ndos");
    let (mut document, text) = open(&path);
    assert_eq!(text, "una\r\ndos");
    assert_eq!(document.path(), path);
    assert_eq!(document.save("una\r\nnueva\ndos"), Ok(Vec::new()));
    assert_eq!(fs::read(&path).unwrap(), b"\xEF\xBB\xBFuna\r\nnueva\r\ndos");
    // Lo que recuerda es ya lo guardado: ni es un conflicto ni lo pisa otro sin que se note.
    assert_eq!(document.check(), Ok(OnDisk::Same));
    assert_eq!(document.save(""), Ok(Vec::new()));
    assert_eq!(fs::read(&path).unwrap(), b"\xEF\xBB\xBF");
    let (reopened, text) = open(&path);
    assert!(reopened.seen == document.seen);
    assert_eq!(text, "");
    assert_eq!(folder.names(), ["a.txt"]);
}

#[test]
fn lo_que_no_se_puede_editar_se_dice() {
    let folder = TempDir::new("no-editable");
    let why = |path: &Path| match open_up_to(path, 4).unwrap() {
        Opened::Text(_) => None,
        Opened::NotEditable(why) => Some(why),
    };
    assert_eq!(why(&folder.file("justo", "1234")), None);
    assert_eq!(
        why(&folder.file("largo", "12345")),
        Some(NotEditable::TooBig)
    );
    // Antes de mirar qué lleva: no se ha leído entero.
    assert_eq!(
        why(&folder.file("largo-binario", "\0\0\0\0\0")),
        Some(NotEditable::TooBig)
    );
    assert_eq!(
        why(&folder.file("binario", "\0")),
        Some(NotEditable::Binary)
    );
    assert_eq!(
        why(&folder.file("latin1", b"a\xF1o")),
        Some(NotEditable::NotUtf8)
    );
    assert_eq!(why(folder.path()), Some(NotEditable::NotAFile));
    assert_eq!(why(&folder.path().join("no")), Some(NotEditable::Missing));
    assert_eq!(
        why(&folder.path().join("no/a.txt")),
        Some(NotEditable::Missing)
    );
    // Un archivo donde debería haber una carpeta.
    assert_eq!(
        why(&folder.path().join("justo/a.txt")),
        Some(NotEditable::Missing)
    );
    // Un dispositivo, que se leería sin acabar nunca o como si estuviera vacío. Windows no dice ni
    // qué es.
    if cfg!(windows) {
        assert!(crate::open(Path::new(r"\\.\NUL")).is_err());
    } else {
        assert_eq!(why(Path::new("/dev/zero")), Some(NotEditable::NotAFile));
    }
}

#[test]
fn el_tope_es_de_50_megas() {
    let folder = TempDir::new("tope");
    let path = folder.file("largo", "");
    let file = File::options().write(true).open(&path).unwrap();
    file.set_len(MAX_BYTES + 1).unwrap();
    assert_eq!(
        crate::open(&path),
        Ok(Opened::NotEditable(NotEditable::TooBig))
    );
    assert_eq!(MAX_BYTES, 52_428_800);
}

#[test]
fn una_ruta_a_medias_se_completa() {
    // `cargo test` corre en la carpeta del crate.
    let (document, _) = open(Path::new("Cargo.toml"));
    assert_eq!(
        document.path(),
        std::env::current_dir().unwrap().join("Cargo.toml")
    );
}

#[test]
fn lo_que_ha_puesto_otro_no_se_pisa() {
    let folder = TempDir::new("conflicto");
    let path = folder.file("a.txt", "una");
    let then = make_old(&path);
    let (mut document, _) = open(&path);
    // Lo mismo de largo y con la misma fecha: solo se nota leyéndolo.
    fs::write(&path, "dos").unwrap();
    File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(then)
        .unwrap();
    assert_eq!(document.check(), Ok(OnDisk::Changed));
    assert_eq!(document.save("mía"), Err(changed(&path)));
    // Ni con lo que se leyó, que para quien lo tiene abierto no es un cambio.
    assert_eq!(document.save("una"), Err(changed(&path)));
    assert_eq!(fs::read(&path).unwrap(), b"dos");
    assert_eq!(folder.names(), ["a.txt"]);
    // Después de verlo, sí.
    let (mut document, text) = open(&path);
    assert_eq!(text, "dos");
    assert_eq!(document.save("mía"), Ok(Vec::new()));
    assert_eq!(fs::read(&path).unwrap(), "mía".as_bytes());
}

#[test]
fn con_otra_fecha_o_siendo_otro_archivo_sigue_igual() {
    let folder = TempDir::new("fecha");
    let path = folder.file("a.txt", "una");
    let (mut document, _) = open(&path);
    make_old(&path);
    assert_eq!(document.check(), Ok(OnDisk::Same));
    fs::rename(folder.file("b.txt", "una"), &path).unwrap();
    assert_eq!(document.check(), Ok(OnDisk::Same));
    assert_eq!(document.save("dos"), Ok(Vec::new()));
    assert_eq!(fs::read(&path).unwrap(), b"dos");
}

#[test]
fn si_otro_ya_ha_escrito_lo_mismo_no_es_un_conflicto() {
    let folder = TempDir::new("lo-mismo");
    let path = folder.file("a.txt", "una");
    let (mut document, _) = open(&path);
    fs::write(&path, "dos").unwrap();
    let then = make_old(&path);
    assert_eq!(document.save("dos"), Ok(Vec::new()));
    assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), then);
    assert_eq!(document.check(), Ok(OnDisk::Same));
    // Ni si lo escribe mientras se está guardando.
    for (step, text) in BEFORE.into_iter().zip(["tres", "cuatro", "cinco"]) {
        let saved = document.save_in_steps(text, &mut |now| {
            if now == step {
                fs::write(&path, text)?;
            }
            Ok(())
        });
        assert_eq!(saved, Ok(Vec::new()), "{step:?}");
        assert_eq!(document.check(), Ok(OnDisk::Same), "{step:?}");
        assert_eq!(folder.names(), ["a.txt"], "{step:?}");
    }
}

#[test]
fn si_ya_no_esta_se_dice_y_se_puede_volver_a_crear() {
    let folder = TempDir::new("borrado");
    let path = folder.file("a.txt", b"\xEF\xBB\xBFuna\r\n");
    let (mut document, _) = open(&path);
    fs::remove_file(&path).unwrap();
    assert_eq!(document.check(), Ok(OnDisk::Gone));
    // Ni con lo que se leyó: guardar no resucita un archivo.
    assert_eq!(document.save("una\r\n"), Err(gone(&path)));
    assert!(folder.names().is_empty());
    assert_eq!(document.recreate("dos\n"), Ok(()));
    assert_eq!(fs::read(&path).unwrap(), b"\xEF\xBB\xBFdos\r\n");
    assert_eq!(folder.names(), ["a.txt"]);
    assert_eq!(document.check(), Ok(OnDisk::Same));
    assert_eq!(document.save("tres\n"), Ok(Vec::new()));
}

#[test]
fn volver_a_crearlo_no_pisa_lo_que_haya() {
    let folder = TempDir::new("vuelto");
    let path = folder.file("a.txt", "una");
    let (mut document, _) = open(&path);
    fs::write(&path, "de otro").unwrap();
    assert_eq!(document.recreate("mía"), Err(changed(&path)));
    assert_eq!(fs::read(&path).unwrap(), b"de otro");
    // Lo mismo que se quería poner ya está puesto.
    assert_eq!(document.recreate("de otro"), Ok(()));
    fs::remove_file(&path).unwrap();
    fs::create_dir(&path).unwrap();
    assert_eq!(document.check(), Ok(OnDisk::Changed));
    assert_eq!(document.recreate("mía"), Err(changed(&path)));
    assert_eq!(document.save("mía"), Err(changed(&path)));
    assert_eq!(folder.names(), ["a.txt"]);
    // Y si aparece justo antes de ponerlo, tampoco.
    fs::remove_dir(&path).unwrap();
    let recreated = document.try_recreate("mía", &mut |_| fs::write(&path, "de otro"));
    assert!(matches!(recreated, Err(Stop::Changed)), "{recreated:?}");
    assert_eq!(fs::read(&path).unwrap(), b"de otro");
    assert_eq!(folder.names(), ["a.txt"]);
}

#[test]
fn si_falta_la_carpeta_no_se_crea() {
    let folder = TempDir::new("carpeta");
    let inside = folder.path().join("tarea");
    fs::create_dir(&inside).unwrap();
    let path = inside.join("a.txt");
    fs::write(&path, "una").unwrap();
    let (mut document, _) = open(&path);
    fs::remove_dir_all(&inside).unwrap();
    assert_eq!(document.check(), Ok(OnDisk::Gone));
    assert_eq!(document.save("dos"), Err(gone(&path)));
    let error = document.recreate("dos").unwrap_err();
    assert!(matches!(error, SaveError::NotSaved { .. }), "{error:?}");
    assert!(!inside.exists());
}

#[test]
fn lo_que_cambia_otro_mientras_se_guarda_no_se_pisa() {
    let folder = TempDir::new("a-la-vez");
    for step in BEFORE {
        let path = folder.file("a.txt", "una");
        let (mut document, _) = open(&path);
        let mut interfere = |now| {
            if now == step {
                fs::write(&path, "de otro")?;
            }
            Ok(())
        };
        let saved = document.save_in_steps("mía", &mut interfere);
        assert_eq!(saved, Err(changed(&path)), "{step:?}");
        assert_eq!(fs::read(&path).unwrap(), b"de otro", "{step:?}");

        let (mut document, _) = open(&path);
        let mut remove = |now| {
            if now == step {
                fs::remove_file(&path)?;
            }
            Ok(())
        };
        let saved = document.save_in_steps("mía", &mut remove);
        assert_eq!(saved, Err(gone(&path)), "{step:?}");
        assert!(folder.names().is_empty(), "{step:?}");
    }
}

#[test]
fn lo_que_pone_otro_mientras_se_vuelve_a_leer_no_se_pisa() {
    let folder = TempDir::new("se-vuelve-a-leer");
    let path = folder.file("a.txt", "una");
    // Lo cambia por otro archivo, que es como guardan muchos programas, y también este.
    let put = |text: &str| {
        let new = folder.file("b.txt", text);
        disk::insist(|| fs::rename(&new, &path))
    };
    let (mut document, _) = open(&path);
    let saved = document.save_in_steps("mía", &mut |step| match step {
        Step::Ready => put("de otro"),
        _ => Ok(()),
    });
    assert_eq!(saved, Err(changed(&path)));
    assert_eq!(fs::read(&path).unwrap(), b"de otro");
    assert_eq!(folder.names(), ["a.txt"]);

    // Otro archivo con lo que se leyó no es un conflicto. Tampoco si cada vez que se mira es otro,
    // como en un disco que no sepa decir cuál es cada uno.
    let (mut document, _) = open(&path);
    for (text, times) in [("mía", 1), ("mía otra vez", usize::MAX)] {
        let before = fs::read_to_string(&path).unwrap();
        let mut looks = 0;
        let saved = document.save_in_steps(text, &mut |step| {
            if step == Step::Ready {
                looks += 1;
                if looks <= times {
                    put(&before)?;
                }
            }
            Ok(())
        });
        assert_eq!(saved, Ok(Vec::new()));
        assert!(looks > 1, "{looks}");
        assert_eq!(fs::read_to_string(&path).unwrap(), text);
    }

    // Y si después de uno igual pone otro distinto, sí lo es.
    let mut theirs = ["mía otra vez", "de otro más"].into_iter();
    let saved = document.save_in_steps("mía", &mut |step| match step {
        Step::Ready => theirs.next().map_or(Ok(()), put),
        _ => Ok(()),
    });
    assert_eq!(saved, Err(changed(&path)));
    assert_eq!(fs::read(&path).unwrap(), "de otro más".as_bytes());

    // Y si lo quita, guardar no lo resucita.
    let (mut document, _) = open(&path);
    let saved = document.save_in_steps("más", &mut |step| match step {
        Step::Ready => fs::remove_file(&path),
        _ => Ok(()),
    });
    assert_eq!(saved, Err(gone(&path)));
    assert!(folder.names().is_empty());
}

#[test]
fn varios_que_guardan_a_la_vez_en_la_misma_carpeta_no_se_estorban() {
    let folder = TempDir::new("varios");
    thread::scope(|scope| {
        for name in ["1", "2", "3", "4", "5", "6", "7", "8"] {
            let path = folder.file(name, "");
            scope.spawn(move || {
                let (mut document, _) = open(&path);
                for turn in 0..20 {
                    // Uno que no se toca desde hace tiempo, que es lo normal.
                    make_old(&path);
                    let text = format!("{name} {turn}");
                    assert_eq!(document.save(&text), Ok(Vec::new()), "{text}");
                    assert_eq!(read_while_replaced(&path).unwrap(), text.as_bytes());
                }
            });
        }
    });
    assert_eq!(folder.names().len(), 8);
}

#[test]
fn lo_guardado_tiene_fecha_nueva() {
    let folder = TempDir::new("fecha-nueva");
    let path = folder.file("a.txt", "una");
    let (mut document, _) = open(&path);
    // Con ella saben los demás programas que ha cambiado. También si queda vacío: no se escribe
    // ni un byte.
    for text in ["dos", ""] {
        let then = make_old(&path);
        assert_eq!(document.save(text), Ok(Vec::new()));
        let now = fs::metadata(&path).unwrap().modified().unwrap();
        assert!(now > then, "{text:?}");
    }
}

#[test]
fn si_falla_a_la_mitad_queda_lo_de_antes() {
    let folder = TempDir::new("lleno");
    let path = folder.file("a.txt", "una");
    let (mut document, _) = open(&path);
    for step in STEPS {
        let mut fill = |now| {
            if now == step {
                return Err(io::ErrorKind::StorageFull.into());
            }
            Ok(())
        };
        let error = document.save_in_steps("dos", &mut fill).unwrap_err();
        assert!(matches!(error, SaveError::NotSaved { .. }), "{error:?}");
        assert_eq!(fs::read(&path).unwrap(), b"una", "{step:?}");
        assert_eq!(folder.names(), ["a.txt"], "{step:?}");
    }
    // Cuando vuelve a haber sitio, se guarda.
    assert_eq!(document.save("dos"), Ok(Vec::new()));
    assert_eq!(fs::read(&path).unwrap(), b"dos");
}

const DIE_AT: &str = "TG_DOC_DIE_AT";
const DIE_WITH: &str = "TG_DOC_DIE_WITH";

/// Si no lo lanza el de abajo, no hace nada. Si lo lanza, guarda y muere a la mitad: `exit` no
/// suelta nada de lo que tenga en marcha, así que en el disco queda lo mismo que si lo matan.
#[test]
fn quien_muere_guardando() {
    let (Some(at), Some(path)) = (std::env::var_os(DIE_AT), std::env::var_os(DIE_WITH)) else {
        return;
    };
    let (mut document, _) = open(Path::new(&path));
    let _ = document.save_in_steps("dos", &mut |step| {
        if *at == *format!("{step:?}") {
            std::process::exit(7);
        }
        Ok(())
    });
}

#[test]
fn si_muere_a_la_mitad_queda_lo_de_antes() {
    let folder = TempDir::new("muere");
    let (_, module) = module_path!().split_once("::").unwrap();
    for step in STEPS {
        let path = folder.file("a.txt", "una");
        let child = std::process::Command::new(std::env::current_exe().unwrap())
            .args([&format!("{module}::quien_muere_guardando"), "--exact"])
            .env(DIE_AT, format!("{step:?}"))
            .env(DIE_WITH, &path)
            .output()
            .unwrap();
        assert_eq!(child.status.code(), Some(7), "{step:?}: {child:?}");
        assert_eq!(fs::read(&path).unwrap(), b"una", "{step:?}");
        // Quien viene después guarda igual, aunque esté lo que dejó el otro.
        let (mut document, _) = open(&path);
        assert_eq!(document.save("tres"), Ok(Vec::new()));
        assert_eq!(fs::read(&path).unwrap(), b"tres");
    }
    // Tres dejaron el archivo aparte. Al cabo de una hora lo quita el siguiente que guarde.
    let left: Vec<_> = folder
        .names()
        .into_iter()
        .filter(|name| name != "a.txt")
        .collect();
    assert_eq!(left.len(), 3, "{left:?}");
    let mine = [
        ".termigod-1-2.tmp.txt",
        ".termigod-x-1.tmp",
        ".termigod-1.tmp",
        "a.tmp",
    ];
    for name in left.iter().map(String::as_str).chain(mine) {
        let path = folder.path().join(name);
        fs::write(&path, "").unwrap();
        make_old(&path);
    }
    let recent = folder.file(".termigod-1-1.tmp", "");
    let (mut document, _) = open(&folder.path().join("a.txt"));
    assert_eq!(document.save("cuatro"), Ok(Vec::new()));
    let mut expected = vec!["a.txt", ".termigod-1-1.tmp"];
    expected.extend(mine);
    expected.sort_unstable();
    assert_eq!(folder.names(), expected);
    assert!(recent.exists());
}

#[test]
fn uno_de_solo_lectura_no_se_toca() {
    let folder = TempDir::new("solo-lectura");
    let path = folder.file("a.txt", "una");
    let (mut document, _) = open(&path);
    let before = fs::metadata(&path).unwrap().permissions();
    let mut permissions = before.clone();
    permissions.set_readonly(true);
    fs::set_permissions(&path, permissions).unwrap();
    // El administrador de Linux escribe en cualquiera.
    if cfg!(windows) || File::options().write(true).open(&path).is_err() {
        let path = path.clone();
        assert_eq!(document.save("dos"), Err(SaveError::ReadOnly { path }));
        assert_eq!(folder.names(), ["a.txt"]);
    }
    assert!(fs::metadata(&path).unwrap().permissions().readonly());
    assert_eq!(fs::read(&path).unwrap(), b"una");
    fs::set_permissions(&path, before).unwrap();
    assert_eq!(document.save("dos"), Ok(Vec::new()));
}

#[test]
fn un_enlace_se_sigue_y_se_queda() {
    let folder = TempDir::new("enlace");
    fs::create_dir(folder.path().join("lejos")).unwrap();
    let target = folder.file("lejos/a.txt", "una");
    let link = folder.path().join("enlace.txt");
    // Con el separador de cada sistema: en Windows, uno con `/` no lleva a ningún sitio.
    if !symlink(&Path::new("lejos").join("a.txt"), &link) {
        return;
    }
    let (mut document, text) = open(&link);
    assert_eq!(text, "una");
    assert_eq!(document.path(), link);
    // La copia de lo no guardado es la misma se abra por donde se abra.
    assert_eq!(document.real(), open(&target).0.real());
    assert_eq!(document.save("dos"), Ok(Vec::new()));
    assert!(link.is_symlink());
    assert_eq!(fs::read(&target).unwrap(), b"dos");
    // El archivo aparte va con el de verdad, y no queda en ninguna de las dos carpetas.
    assert_eq!(folder.names(), ["enlace.txt", "lejos"]);
    assert_eq!(names(&folder.path().join("lejos")), ["a.txt"]);

    fs::write(&target, "de otro").unwrap();
    assert_eq!(document.save("tres"), Err(changed(&link)));
    fs::remove_file(&target).unwrap();
    assert_eq!(document.check(), Ok(OnDisk::Gone));
    assert_eq!(document.recreate("cuatro"), Ok(()));
    assert!(link.is_symlink());
    assert_eq!(fs::read(&target).unwrap(), b"cuatro");
    // Uno que da vueltas no cuelga a nadie.
    let circle = folder.path().join("circulo");
    symlink(&circle, &circle);
    assert!(!matches!(crate::open(&circle), Ok(Opened::Text(_))));
    assert_eq!(disk::follow(&circle), circle);
}

#[test]
fn un_enlace_que_pasa_a_otro_archivo_mientras_se_guarda_es_un_conflicto() {
    let folder = TempDir::new("enlace-otro");
    // Es la carpeta la que cambia, porque un enlace a un archivo pide permiso en Windows. Los dos
    // archivos tienen lo mismo, para que no lo delate la huella.
    let [one, other] = ["una", "otra"].map(|name| {
        let inside = folder.path().join(name);
        fs::create_dir(&inside).unwrap();
        fs::write(inside.join("a.txt"), "una").unwrap();
        inside
    });
    let link = folder.path().join("enlace");
    link_folder(&one, &link);
    let path = link.join("a.txt");
    let (mut document, _) = open(&path);
    for (when, target) in [(Step::Written, &other), (Step::Ready, &one)] {
        let saved = document.save_in_steps("dos", &mut |step| {
            if step == when {
                unlink_folder(&link);
                link_folder(target, &link);
            }
            Ok(())
        });
        assert_eq!(saved, Err(changed(&path)), "{when:?}");
        for inside in [&one, &other] {
            assert_eq!(fs::read(inside.join("a.txt")).unwrap(), b"una");
            assert_eq!(names(inside), ["a.txt"]);
        }
    }
    unlink_folder(&link);
}

#[test]
fn con_un_enlace_duro_el_otro_nombre_sigue_con_lo_de_antes_y_se_dice() {
    let folder = TempDir::new("enlace-duro");
    let path = folder.file("a.txt", "una");
    let other = folder.path().join("b.txt");
    fs::hard_link(&path, &other).unwrap();
    let (mut document, _) = open(&path);
    assert_eq!(document.save("dos"), Ok(vec![NotKept::OtherNames]));
    assert_eq!(fs::read(&path).unwrap(), b"dos");
    assert_eq!(fs::read(&other).unwrap(), b"una");
    // Ya son dos archivos.
    assert_eq!(document.save("tres"), Ok(Vec::new()));
}

#[test]
fn con_nombres_y_rutas_muy_largos() {
    let folder = TempDir::new("largo");
    let mut path = folder.path().to_owned();
    // 200 letras de cada vez: con dos ya no cabe en las 260 de Windows.
    for _ in 0..2 {
        path.push("c".repeat(200));
    }
    fs::create_dir_all(&path).unwrap();
    // El más largo que admiten los tres sistemas: no cabe ni una letra más.
    let path = path.join("n".repeat(255));
    fs::write(&path, "una").unwrap();
    let (mut document, _) = open(&path);
    assert_eq!(document.save("dos"), Ok(Vec::new()));
    assert_eq!(fs::read(&path).unwrap(), b"dos");
}

#[test]
fn quien_lee_a_la_vez_ve_siempre_uno_entero() {
    let folder = TempDir::new("lector");
    let (one, other) = ("1".repeat(100_000), "2".repeat(70_000));
    let path = folder.file("a.txt", &one);
    let (mut document, _) = open(&path);
    let is_done = AtomicBool::new(false);
    let read = thread::scope(|scope| {
        let reader = scope.spawn(|| {
            let mut read = 0;
            while !is_done.load(Ordering::Relaxed) || read == 0 {
                let bytes = read_while_replaced(&path).unwrap();
                assert!(
                    bytes == one.as_bytes() || bytes == other.as_bytes(),
                    "medio archivo"
                );
                read += 1;
            }
            read
        });
        let texts = [&other, &one].into_iter().cycle().take(100);
        let saved: Vec<_> = texts.map(|text| document.save(text)).collect();
        // Antes de comprobar nada: si algo fallara, el otro hilo no acabaría nunca.
        is_done.store(true, Ordering::Relaxed);
        assert_eq!(saved, vec![Ok(Vec::new()); 100]);
        reader.join().unwrap()
    });
    assert!(read > 0);
    assert_eq!(folder.names(), ["a.txt"]);
}

#[test]
fn al_azar_lo_guardado_es_siempre_lo_de_antes_o_lo_nuevo_entero() {
    let folder = TempDir::new("azar");
    let path = folder.path().join("a.txt");
    let mut random = Random(0xD0C);
    for turn in 0..300 {
        let before = random.text();
        fs::write(&path, &before).unwrap();
        let (mut document, _) = open(&path);
        let after = random.text();
        let new = document.shape.encode(&after);
        // En un paso cualquiera, o en ninguno, falla o escribe otro.
        let step = random.pick(&[None, Some(BEFORE[0]), Some(BEFORE[1]), Some(BEFORE[2])]);
        let theirs = (random.below(2) == 0).then(|| random.text());
        let saved = document.save_in_steps(&after, &mut |now| match &theirs {
            _ if step != Some(now) => Ok(()),
            Some(theirs) => fs::write(&path, theirs),
            None => Err(io::ErrorKind::StorageFull.into()),
        });
        let on_disk = fs::read(&path).unwrap();
        let context = format!("{turn}: {before:?} {after:?} {step:?} {theirs:?} {saved:?}");
        match saved {
            Ok(_) => assert_eq!(on_disk, new, "{context}"),
            Err(SaveError::Changed { .. }) => {
                assert_eq!(on_disk, theirs.unwrap().as_bytes(), "{context}");
            }
            Err(SaveError::NotSaved { .. }) => assert_eq!(on_disk, before.as_bytes(), "{context}"),
            Err(_) => panic!("{context}"),
        }
        assert_eq!(folder.names(), ["a.txt"], "{context}");
    }
}

#[test]
fn el_texto_no_sale_en_ningun_mensaje() {
    let folder = TempDir::new("mensajes");
    let secret = "contraseña1234";
    let path = folder.file("a.txt", secret);
    let opened = crate::open(&path).unwrap();
    let Opened::Text(mut file) = opened.clone() else {
        panic!("es un texto");
    };
    fs::write(&path, format!("{secret}5")).unwrap();
    let error = file.document.save(secret).unwrap_err();
    let said = format!("{opened:?} {file:?} {error:?} {error}");
    assert!(!said.contains("contraseña"), "{said}");
    assert!(said.contains("a.txt"), "{said}");
    // Ni la huella, con la que se puede probar si es una contraseña corta.
    assert!(!said.contains("sha256"), "{said}");
}

#[test]
fn los_mensajes_son_frases() {
    let path = PathBuf::from("a.txt");
    let why = "disco lleno".to_owned();
    for (error, expected) in [
        (
            changed(&path),
            "«a.txt» ha cambiado desde que se abrió, y no se ha guardado encima",
        ),
        (gone(&path), "«a.txt» ya no está"),
        (
            SaveError::ReadOnly { path: path.clone() },
            "«a.txt» es de solo lectura",
        ),
        (
            SaveError::NotSaved {
                path: path.clone(),
                why: why.clone(),
            },
            "no se puede guardar «a.txt»: disco lleno",
        ),
    ] {
        assert_eq!(error.to_string(), expected);
    }
    assert_eq!(
        Unreadable { path, why }.to_string(),
        "no se puede leer «a.txt»: disco lleno"
    );
}

#[cfg(windows)]
mod on_windows {
    use std::io::Write;
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
    use std::time::{Duration, SystemTime};

    use super::*;
    use crate::testing::{other_program, share};

    const HIDDEN: u32 = 2;
    const SYSTEM: u32 = 4;
    const DELETE: u32 = 0x1_0000;

    #[test]
    fn si_lo_tiene_otro_programa_no_se_toca() {
        let folder = TempDir::new("ocupado");
        // Sin dejar leer, y dejando leer y escribir pero no quitarlo. A la vez, porque con cada uno
        // se espera más de un segundo.
        thread::scope(|scope| {
            for shared in [share::NOTHING, share::READ, share::READ | share::WRITE] {
                let path = folder.file(&format!("{shared}.txt"), "una");
                scope.spawn(move || {
                    let (mut document, _) = open(&path);
                    let other = other_program(&path, shared);
                    let error = document.save("dos").unwrap_err();
                    assert!(
                        matches!(error, SaveError::NotSaved { .. }),
                        "{shared}: {error:?}"
                    );
                    // Y se dice por qué: 32 es que lo tiene otro, y no que falte permiso.
                    assert!(error.to_string().contains("(os error 32)"), "{error}");
                    drop(other);
                    assert_eq!(fs::read(&path).unwrap(), b"una", "{shared}");
                });
            }
            // Uno que lo comparte todo, pero lo tiene para escribir: puede estar a medias.
            let path = folder.file("escribir.txt", "una");
            scope.spawn(move || {
                let (mut document, _) = open(&path);
                let _other = File::options().write(true).open(&path).unwrap();
                let error = document.save("dos").unwrap_err();
                assert!(matches!(error, SaveError::NotSaved { .. }), "{error:?}");
                assert_eq!(fs::read(&path).unwrap(), b"una");
            });
            let path = folder.file("leer.txt", "una");
            scope.spawn(move || {
                let (document, _) = open(&path);
                let _other = other_program(&path, share::NOTHING);
                assert!(document.check().is_err());
                assert!(crate::open(&path).is_err());
            });
        });
        assert_eq!(
            folder.names(),
            ["0.txt", "1.txt", "3.txt", "escribir.txt", "leer.txt"]
        );
    }

    #[test]
    fn si_otro_programa_lo_suelta_enseguida_se_guarda() {
        let folder = TempDir::new("soltado");
        let path = folder.file("a.txt", "una");
        let (mut document, _) = open(&path);
        for (shared, text) in [
            (share::NOTHING, "dos"),
            (share::READ | share::WRITE, "tres"),
        ] {
            let other = other_program(&path, shared);
            thread::scope(|scope| {
                scope.spawn(move || {
                    thread::sleep(Duration::from_millis(50));
                    drop(other);
                });
                assert_eq!(document.save(text), Ok(Vec::new()));
            });
            assert_eq!(fs::read(&path).unwrap(), text.as_bytes());
        }
    }

    #[test]
    fn si_quien_lo_tiene_lo_cambia_antes_de_soltarlo_no_se_pisa() {
        let folder = TempDir::new("soltado-cambiado");
        let path = folder.file("a.txt", "una");
        let (mut document, _) = open(&path);
        // Deja leerlo y escribir en él, pero no cambiarlo por otro.
        let shared = share::READ | share::WRITE;
        let mut other = File::options();
        let mut other = other.write(true).share_mode(shared).open(&path).unwrap();
        thread::scope(|scope| {
            scope.spawn(move || {
                thread::sleep(Duration::from_millis(50));
                other.write_all(b"de otro").unwrap();
            });
            assert_eq!(document.save("mía"), Err(changed(&path)));
        });
        assert_eq!(fs::read(&path).unwrap(), b"de otro");
        assert_eq!(folder.names(), ["a.txt"]);
    }

    #[test]
    fn lo_que_escribe_otro_mientras_se_espera_no_se_pisa() {
        let folder = TempDir::new("espera");
        let path = folder.file("a.txt", "una");
        let (mut document, _) = open(&path);
        // Quien lo lee no deja que se cambie por otro, y antes de que lo suelte, un tercero
        // escribe en cuanto le dejan: lo intenta sin parar desde el primer intento de cambiarlo.
        let reader = other_program(&path, share::READ | share::WRITE);
        let writer = path.clone();
        let (start, started) = std::sync::mpsc::channel();
        thread::scope(|scope| {
            scope.spawn(move || {
                started.recv().unwrap();
                while fs::write(&writer, "de otro").is_err() {}
                drop(reader);
            });
            let saved = document.save_in_steps("mía", &mut |step| {
                if step == Step::Ready {
                    start.send(()).map_err(io::Error::other)?;
                }
                Ok(())
            });
            // Si no se ha llegado a avisar al otro hilo, que no espere siempre.
            drop(start);
            assert_eq!(saved, Err(changed(&path)));
        });
        assert_eq!(fs::read(&path).unwrap(), b"de otro");
        assert_eq!(folder.names(), ["a.txt"]);
    }

    #[test]
    fn el_disco_de_los_tests_cambia_un_archivo_abierto_por_otro() {
        // Si no, los dos de al lado no podrían pasar siempre.
        let folder = TempDir::new("sondeo");
        assert!(disk::replaces_open(folder.path()).unwrap());
        assert!(folder.names().is_empty());
    }

    #[test]
    fn entre_mirar_y_cambiarlo_nadie_puede_escribir_en_el() {
        let folder = TempDir::new("sujeto");
        let path = folder.file("a.txt", "una");
        let (mut document, _) = open(&path);
        let mut tried = None;
        let saved = document.save_in_steps("mía", &mut |step| {
            if step == Step::Ready {
                tried = Some(fs::write(&path, "de otro").map_err(|error| error.raw_os_error()));
                // Leerlo y quitarlo, sí.
                assert_eq!(fs::read(&path)?, b"una");
                File::options().access_mode(DELETE).open(&path)?;
            }
            Ok(())
        });
        assert_eq!(saved, Ok(Vec::new()));
        assert_eq!(tried, Some(Err(Some(32))));
        assert_eq!(fs::read(&path).unwrap(), "mía".as_bytes());
        // Y después, sí.
        fs::write(&path, "de otro").unwrap();
    }

    #[test]
    fn si_quien_lo_tiene_lo_comparte_todo_se_guarda_y_el_sigue_con_lo_de_antes() {
        let folder = TempDir::new("compartido");
        let path = folder.file("a.txt", "una");
        let (mut document, _) = open(&path);
        let mut other = File::open(&path).unwrap();
        assert_eq!(document.save("dos"), Ok(Vec::new()));
        assert_eq!(fs::read(&path).unwrap(), b"dos");
        let mut read = String::new();
        other.read_to_string(&mut read).unwrap();
        assert_eq!(read, "una");
    }

    #[test]
    fn se_conservan_los_atributos_la_fecha_de_creacion_y_los_flujos_alternativos() {
        let folder = TempDir::new("atributos");
        let path = folder.path().join("a.txt");
        let file = File::options()
            .write(true)
            .create_new(true)
            .attributes(HIDDEN | SYSTEM)
            .open(&path)
            .unwrap();
        let created = SystemTime::now() - Duration::from_secs(1_000_000);
        let times = std::os::windows::fs::FileTimesExt::set_created(fs::FileTimes::new(), created);
        file.set_times(times).unwrap();
        drop(file);
        let created = fs::metadata(&path).unwrap().created().unwrap();
        let mut stream = path.clone().into_os_string();
        stream.push(":Zone.Identifier");
        fs::write(&stream, "[ZoneTransfer]\r\nZoneId=3\r\n").unwrap();

        // Más largo que lo que había y más corto.
        let (mut document, _) = open(&path);
        for text in ["una larga", "dos"] {
            let saved = document.save_in_steps(text, &mut |step| {
                if step == Step::Ready {
                    // Ya en el archivo aparte: si no, Windows le pone a veces la de antes al
                    // cambiarle el nombre, y no siempre.
                    let names = folder.names();
                    let new = folder.path().join(&names[0]);
                    assert_eq!(names.len(), 2);
                    assert_eq!(fs::metadata(new)?.created()?, created);
                }
                Ok(())
            });
            assert_eq!(saved, Ok(Vec::new()));
            assert_eq!(fs::read(&path).unwrap(), text.as_bytes());
            let metadata = fs::metadata(&path).unwrap();
            assert_eq!(
                metadata.file_attributes() & (HIDDEN | SYSTEM),
                HIDDEN | SYSTEM
            );
            assert_eq!(metadata.created().unwrap(), created);
            assert_eq!(
                fs::read(&stream).unwrap(),
                b"[ZoneTransfer]\r\nZoneId=3\r\n"
            );
        }
    }
}

#[cfg(unix)]
mod on_unix {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};

    use super::*;

    fn set_mode(path: &Path, mode: u32) {
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    }

    fn mode(path: &Path) -> u32 {
        fs::metadata(path).unwrap().mode() & 0o7777
    }

    #[test]
    fn se_conservan_los_permisos() {
        let folder = TempDir::new("permisos");
        let path = folder.file("a.sh", "una");
        for expected in [0o600, 0o644, 0o755, 0o666, 0o604] {
            set_mode(&path, expected);
            let (mut document, text) = open(&path);
            assert_eq!(document.save(&format!("{text}.")), Ok(Vec::new()));
            assert_eq!(mode(&path), expected, "{expected:o}");
            // Y si hay que volver a crearlo, también: uno privado no pasa a verlo cualquiera.
            fs::remove_file(&path).unwrap();
            assert_eq!(document.recreate("otra"), Ok(()));
            assert_eq!(mode(&path), expected, "{expected:o}");
        }
        // Lo que se le cambia mientras está abierto cuenta.
        let (mut document, _) = open(&path);
        set_mode(&path, 0o640);
        assert_eq!(document.save("mas"), Ok(Vec::new()));
        assert_eq!(document.mode, Some(0o640));
        assert_eq!(mode(&path), 0o640);
    }

    #[test]
    fn lo_que_escribe_otro_en_el_mientras_se_vuelve_a_leer_no_se_pisa() {
        let folder = TempDir::new("escribe");
        let path = folder.file("a.txt", "una");
        // Lo que escribe ocupa lo mismo: solo lo delata la fecha.
        make_old(&path);
        let (mut document, _) = open(&path);
        let saved = document.save_in_steps("mía", &mut |step| match step {
            Step::Ready => fs::write(&path, "dos"),
            _ => Ok(()),
        });
        assert_eq!(saved, Err(changed(&path)));
        assert_eq!(fs::read(&path).unwrap(), b"dos");
    }

    #[test]
    fn mientras_se_escribe_no_lo_ve_nadie_mas() {
        let folder = TempDir::new("privado");
        let path = folder.file("a.txt", "una");
        set_mode(&path, 0o600);
        let (mut document, _) = open(&path);
        let mut seen = Vec::new();
        let saved = document.save_in_steps("dos", &mut |step| {
            for name in folder.names().iter().filter(|name| *name != "a.txt") {
                seen.push((step, mode(&folder.path().join(name))));
            }
            Ok(())
        });
        assert_eq!(saved, Ok(Vec::new()));
        let private = |step| (step, 0o600);
        assert_eq!(
            seen,
            [Step::Created, Step::Written, Step::Ready].map(private)
        );
    }

    #[test]
    fn quien_lo_tiene_abierto_sigue_con_lo_de_antes() {
        let folder = TempDir::new("abierto");
        let path = folder.file("a.txt", "una");
        let (mut document, _) = open(&path);
        let mut other = File::open(&path).unwrap();
        assert_eq!(document.save("dos"), Ok(Vec::new()));
        let mut read = String::new();
        other.read_to_string(&mut read).unwrap();
        assert_eq!(read, "una");
    }

    #[test]
    fn en_una_carpeta_en_la_que_no_se_puede_escribir_se_dice() {
        let folder = TempDir::new("carpeta-cerrada");
        let path = folder.file("a.txt", "una");
        let (mut document, _) = open(&path);
        set_mode(folder.path(), 0o555);
        // El administrador escribe en cualquiera.
        if fs::write(folder.path().join("prueba"), "").is_err() {
            let error = document.save("dos").unwrap_err();
            assert!(matches!(error, SaveError::NotSaved { .. }), "{error:?}");
            assert_eq!(fs::read(&path).unwrap(), b"una");
        }
        set_mode(folder.path(), 0o755);
    }

    #[test]
    fn una_tuberia_no_se_abre() {
        let folder = TempDir::new("tuberia");
        let path = folder.path().join("tuberia");
        let made = std::process::Command::new("mkfifo")
            .arg(&path)
            .status()
            .unwrap();
        assert!(made.success());
        assert_eq!(
            crate::open(&path),
            Ok(Opened::NotEditable(NotEditable::NotAFile))
        );
    }

    #[test]
    fn se_conservan_los_atributos_extendidos() {
        use rustix::fs::{XattrFlags, getxattr, setxattr};

        let folder = TempDir::new("atributos");
        let path = folder.file("a.txt", "una");
        for (name, value) in [("user.termigod", &b"si"[..]), ("user.vacio", b"")] {
            // Hay discos que no los tienen, y entonces no hay nada que comprobar.
            if setxattr(&path, name, value, XattrFlags::empty()).is_err() {
                eprintln!("sin comprobar: este disco no tiene atributos extendidos");
                return;
            }
        }
        let (mut document, _) = open(&path);
        assert_eq!(document.save("dos"), Ok(Vec::new()));
        for (name, value) in [("user.termigod", &b"si"[..]), ("user.vacio", b"")] {
            let mut found = Vec::with_capacity(8);
            getxattr(&path, name, rustix::buffer::spare_capacity(&mut found)).unwrap();
            assert_eq!(found, value, "{name}");
        }
    }

    /// Los permisos con nombre de Linux: lo que puede cada uno, como los guarda el sistema en un
    /// atributo. El dueño lee y escribe, y el usuario 12345 y el grupo solo leen.
    #[cfg(target_os = "linux")]
    fn acl() -> Vec<u8> {
        let nobody = u32::MAX;
        let entries: [(u16, u16, u32); 5] = [
            (0x01, 6, nobody),
            (0x02, 4, 12345),
            (0x04, 4, nobody),
            (0x10, 4, nobody),
            (0x20, 0, nobody),
        ];
        let mut bytes = 2_u32.to_le_bytes().to_vec();
        for (tag, permissions, id) in entries {
            bytes.extend(tag.to_le_bytes());
            bytes.extend(permissions.to_le_bytes());
            bytes.extend(id.to_le_bytes());
        }
        bytes
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn se_conservan_los_permisos_con_nombre_y_no_se_cogen_los_de_la_carpeta() {
        use rustix::fs::{XattrFlags, getxattr, getxattr_query, setxattr};

        const OF_FILE: &str = "system.posix_acl_access";
        const FOR_NEW: &str = "system.posix_acl_default";

        let folder = TempDir::new("con-nombre");
        let with = folder.file("con.txt", "una");
        let without = folder.file("sin.txt", "una");
        set_mode(&without, 0o644);
        if setxattr(&with, OF_FILE, &acl(), XattrFlags::empty()).is_err() {
            eprintln!("sin comprobar: este disco no tiene permisos con nombre");
            return;
        }
        // Desde ahora, lo que se cree en la carpeta nace con los suyos.
        setxattr(folder.path(), FOR_NEW, &acl(), XattrFlags::empty()).unwrap();
        let born = folder.file("nuevo.txt", "");
        assert!(getxattr_query(&born, OF_FILE).is_ok());

        for path in [&with, &without] {
            let (mut document, _) = open(path);
            assert_eq!(document.save("dos"), Ok(Vec::new()));
        }
        let mut found = Vec::with_capacity(256);
        getxattr(&with, OF_FILE, rustix::buffer::spare_capacity(&mut found)).unwrap();
        assert_eq!(found, acl());
        assert_eq!(mode(&with), 0o640);
        assert!(getxattr_query(&without, OF_FILE).is_err());
        assert_eq!(mode(&without), 0o644);
    }
}
