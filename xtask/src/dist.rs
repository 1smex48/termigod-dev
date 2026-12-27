//! `cargo xtask dist`: junta en `target/dist/app/` lo que se instala en Windows, para que
//! `cargo xtask installer` haga con ello el instalador.
//!
//! **Qué entra**, y nada más:
//!
//! | Archivo | De dónde sale |
//! |---|---|
//! | `termigod.exe` | `target/release/`, ya compilado |
//! | `ghostty-vt.dll`, `conpty/conpty.dll`, `conpty/OpenConsole.exe` | De ahí también, con el SHA-256 que fija `native.rs` |
//! | `fonts/`: las dos familias de letra, cada una con su `OFL.txt` | De ahí también, con el SHA-256 de `SHA256SUMS`, en `crates/ui/tg-ui/assets/fonts/` |
//! | `LICENSE` | La raíz del repositorio |
//! | `LICENCIAS-DE-TERCEROS.txt` | Se hace cada vez, con `third_party.rs` |
//! | `NO-REPARTIR.txt` | Solo con `--for-testing` |
//!
//! **No compila.** Usa lo que dejó `cargo build --package tg-app --release` en la carpeta
//! `target` de la raíz, aunque `CARGO_TARGET_DIR` mande la compilación a otro sitio.
//!
//! **Nada a medias.** Empieza quitando `target/dist/` entera, con el instalador de la vez
//! anterior si lo hay; prepara el paquete en otra carpeta y solo le pone su nombre cuando está
//! completo y comprobado. Si algo falla, no queda ninguno: ni el nuevo ni el de antes. Salvo en
//! un caso: si otro programa tiene abierto un archivo de ahí, Windows no deja quitarla, y
//! entonces no se toca nada, sigue el de antes, entero, y se dice.
//!
//! **Lo que no se puede repartir.** Mientras falte alguna licencia (ver `third_party.rs`), se
//! niega. Con `--for-testing` lo hace igual y mete dentro `NO-REPARTIR.txt`, que lo dice.

use std::collections::BTreeSet;
use std::env;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::hashes::sha256_hex;
use crate::native;
use crate::third_party::{self, Licenses};

const USAGE: &str = "uso: cargo xtask dist [--for-testing]";
const FOR_TESTING: &str = "--for-testing";

/// La plataforma, como la llama Rust. Es la única para la que hay bibliotecas nativas.
const TARGET: &str = "x86_64-pc-windows-msvc";

/// El ejecutable de la app.
pub const PROGRAM: &str = "termigod.exe";
const LICENSE: &str = "LICENSE";
const LICENSES: &str = "LICENCIAS-DE-TERCEROS.txt";
const NOT_TO_SHARE: &str = "NO-REPARTIR.txt";

/// Las bibliotecas nativas: dónde va cada una dentro del paquete, que es donde la busca el
/// programa, y cómo se llama en `native.rs`.
const LIBRARIES: [(&str, &str); 3] = [
    ("ghostty-vt.dll", "bin/ghostty-vt.dll"),
    ("conpty/conpty.dll", "conpty.dll"),
    ("conpty/OpenConsole.exe", "OpenConsole.exe"),
];

/// Las letras y sus licencias: una línea por archivo, con su SHA-256, dos espacios y su nombre.
/// `build.rs`, en `tg-app`, las copia a `fonts/`, y `tg-ui` las carga de ahí.
const FONTS: &str = include_str!("../../crates/ui/tg-ui/assets/fonts/SHA256SUMS");

/// Un archivo del paquete, visto desde su carpeta y con `/`, y el SHA-256 que tiene que dar.
type Pinned = (String, &'static str);

pub fn run(cargo: &OsStr, root: &Path, args: &[OsString]) -> Result<(), String> {
    let for_testing = match args {
        [] => false,
        [flag] if flag == FOR_TESTING => true,
        _ => return Err(USAGE.to_owned()),
    };
    if !native::supported(env::consts::OS, env::consts::ARCH) {
        println!("dist: hoy solo hay instalador para Windows x64; aquí no hay nada que juntar");
        return Ok(());
    }
    // Lo de antes ya no vale, salga esto bien o mal.
    clear(root)?;
    let licenses = third_party::collect(cargo, root, TARGET)?;
    let app = assemble(root, &pinned()?, &licenses, for_testing)?;
    println!("dist: {} está completo y comprobado", app.display());
    if for_testing {
        println!("dist: es para probar y no se puede repartir: lo dice {NOT_TO_SHARE}, dentro");
    }
    Ok(())
}

/// Donde se deja todo lo que tiene que ver con el instalador.
pub fn directory(root: &Path) -> PathBuf {
    root.join("target").join("dist")
}

/// La carpeta del paquete.
pub fn app(root: &Path) -> PathBuf {
    directory(root).join("app")
}

/// Lo que tiene su hash fijado: las bibliotecas nativas, en `native.rs`, y las letras.
pub fn pinned() -> Result<Vec<Pinned>, String> {
    let all = native::libraries();
    let files: Vec<_> = all.iter().flat_map(|library| &library.files).collect();
    let libraries = LIBRARIES.iter().map(|(to, name)| {
        let file = files.iter().find(|file| file.to == *name);
        file.map(|file| ((*to).to_owned(), file.sha256))
            .ok_or_else(|| format!("native.rs no fija el hash de {name}"))
    });
    let fonts = FONTS.lines().map(|line| {
        line.split_once("  ")
            .map(|(hash, name)| (format!("fonts/{name}"), hash))
            .ok_or_else(|| format!("SHA256SUMS tiene una línea que no se entiende: {line}"))
    });
    libraries.chain(fonts).collect()
}

/// Quita lo que dejó la vez anterior. Primero le cambia el nombre, que se hace entero o no se
/// hace: borrándolo en su sitio, al tropezar con un archivo abierto quedaría lo demás. Un
/// programa en marcha sí se mueve, pero no se borra; se queda en `dist.old`, donde no lo busca
/// nadie, y se vuelve a intentar la próxima vez.
fn clear(root: &Path) -> Result<(), String> {
    let folder = directory(root);
    let old = folder.with_extension("old");
    native::remove(&old)?;
    match fs::rename(&folder, &old) {
        Ok(()) => native::remove(&old),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!(
            "no se pudo quitar {}: {error}. ¿Tiene algún programa abierto algo de dentro? No se \
             ha tocado nada: sigue ahí el paquete de antes",
            folder.display()
        )),
    }
}

/// Hace el paquete, donde ya no hay ninguno, lo comprueba y dice dónde está.
fn assemble(
    root: &Path,
    pinned: &[Pinned],
    licenses: &Licenses,
    for_testing: bool,
) -> Result<PathBuf, String> {
    let (folder, app) = (directory(root), app(root));
    if !licenses.missing.is_empty() && !for_testing {
        return Err(format!(
            "esto no se puede repartir: faltan los avisos de licencia de lo que llevan dentro {}. \
             Para probar el instalador sin repartirlo, `cargo xtask dist {FOR_TESTING}`",
            licenses.missing.join(", ")
        ));
    }
    let work = folder.join("app.tmp");
    let result = fill(&work, root, pinned, licenses, for_testing)
        .and_then(|()| check(&work, pinned))
        .and_then(|()| native::rename(&work, &app));
    if let Err(error) = result {
        return Err(match native::remove(&folder) {
            Ok(()) => error,
            Err(left) => format!("{error}. Además, {left}"),
        });
    }
    Ok(app)
}

/// Copia a `work`, que no existe, lo que va en el paquete.
fn fill(
    work: &Path,
    root: &Path,
    pinned: &[Pinned],
    licenses: &Licenses,
    for_testing: bool,
) -> Result<(), String> {
    let release = root.join("target").join("release");
    let compiled = pinned.iter().map(|(name, _)| name.as_str());
    let compiled = compiled.chain([PROGRAM]);
    for name in compiled {
        let from = native::join(&release, name);
        let bytes = native::read_regular(&from).map_err(|problem| {
            format!(
                "{}: {problem}. Compila antes la app con `cargo build --package tg-app --release`",
                from.display()
            )
        })?;
        write(work, name, &bytes)?;
    }
    let license = root.join(LICENSE);
    let license = native::read_regular(&license)
        .map_err(|problem| format!("{}: {problem}", license.display()))?;
    write(work, LICENSE, &license)?;
    write(work, LICENSES, licenses.text.as_bytes())?;
    if for_testing {
        write(work, NOT_TO_SHARE, warning(&licenses.missing).as_bytes())?;
    }
    Ok(())
}

fn write(folder: &Path, name: &str, bytes: &[u8]) -> Result<(), String> {
    let file = native::join(folder, name);
    let parent = file.parent().unwrap_or(folder);
    fs::create_dir_all(parent)
        .and_then(|()| fs::write(&file, bytes))
        .map_err(|error| format!("no se pudo escribir {}: {error}", file.display()))
}

fn warning(missing: &[String]) -> String {
    let mut text = String::from(
        "Esta copia de Termigod es solo para probar el instalador. No se puede repartir.\n",
    );
    if !missing.is_empty() {
        text.push_str("\nFaltan los avisos de licencia de lo que llevan dentro:\n");
        for name in missing {
            text.push_str(&format!("- {name}\n"));
        }
    }
    text
}

/// Comprueba que en `app` está todo lo del paquete y nada más, y que lo que tiene su hash
/// fijado lo da. Dice todos los problemas a la vez.
pub fn check(app: &Path, pinned: &[Pinned]) -> Result<(), String> {
    let mut problems = Vec::new();
    let fixed = [PROGRAM, LICENSE, LICENSES].map(|name| (name, None));
    let pinned = pinned
        .iter()
        .map(|(name, hash)| (name.as_str(), Some(*hash)));
    let mut names = BTreeSet::from([NOT_TO_SHARE]);
    for (name, hash) in fixed.into_iter().chain(pinned) {
        names.insert(name);
        match native::read_regular(&native::join(app, name)) {
            Ok(bytes) if bytes.is_empty() => problems.push(format!("`{name}` está vacío")),
            Ok(bytes) => {
                let actual = sha256_hex(&bytes);
                if let Some(expected) = hash.filter(|hash| *hash != actual) {
                    problems.push(format!(
                        "el SHA-256 de `{name}` es `{actual}` y se esperaba `{expected}`"
                    ));
                }
            }
            Err(problem) => problems.push(format!("`{name}`: {problem}")),
        }
    }
    problems.extend(native::unexpected_files(app, &names));
    if problems.is_empty() {
        return Ok(());
    }
    Err(format!(
        "{} no lleva lo que tiene que llevar:\n  - {}",
        app.display(),
        problems.join("\n  - ")
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{TempFolder, cargo, link_folder};

    /// Tres bibliotecas y una letra de mentira, con los SHA-256 de lo que llevan dentro: «uno»,
    /// «dos», «tres» y «cuatro».
    const FAKE: [(&str, &str); 4] = [
        (
            "ghostty-vt.dll",
            "bf0ec3694e122e067d9964a38ec7d8415781df4b24f442ad767b4621fb98f8c5",
        ),
        (
            "conpty/conpty.dll",
            "c1299854f2b209632ab22aeb848c24c2b02da4b37ecf93a830ee9c7f6f809924",
        ),
        (
            "conpty/OpenConsole.exe",
            "3d5f1d095f03cbeab065f280e5c42801aa0122b683af43b458dfa65fa438b5e8",
        ),
        (
            "fonts/lilex/Lilex-Bold.ttf",
            "0b701c8a16939e2de83ebd55cb55edda407e2dac6fae7c0c627f822effef004f",
        ),
    ];

    fn fake() -> Vec<Pinned> {
        FAKE.map(|(name, hash)| (name.to_owned(), hash)).into()
    }

    /// Un repositorio con la app ya compilada, y con cosas al lado que no van en el paquete.
    fn compiled(label: &str) -> TempFolder {
        let root = TempFolder::new(label);
        for (file, text) in [
            ("LICENSE", "la nuestra"),
            ("target/release/termigod.exe", "programa"),
            ("target/release/termigod.pdb", "no va"),
            ("target/release/ghostty-vt.dll", "uno"),
            ("target/release/conpty/conpty.dll", "dos"),
            ("target/release/conpty/OpenConsole.exe", "tres"),
            ("target/release/conpty/otra.dll", "no va"),
            ("target/release/fonts/lilex/Lilex-Bold.ttf", "cuatro"),
            ("target/release/fonts/lilex/Lilex-Thin.ttf", "no va"),
        ] {
            write(root.path(), file, text.as_bytes()).unwrap();
        }
        root
    }

    fn licenses(missing: &[&str]) -> Licenses {
        Licenses::for_test("las de otros", missing)
    }

    fn make(root: &TempFolder) -> Result<PathBuf, String> {
        clear(root.path())?;
        assemble(root.path(), &fake(), &licenses(&[]), false)
    }

    /// Los archivos que hay en una carpeta, por orden y con lo que llevan dentro.
    fn contents(folder: &Path) -> Vec<(String, String)> {
        let mut found = Vec::new();
        let mut folders = vec![folder.to_path_buf()];
        while let Some(next) = folders.pop() {
            for entry in fs::read_dir(next).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    folders.push(path);
                } else {
                    let name = path.strip_prefix(folder).unwrap().to_string_lossy();
                    let text = fs::read_to_string(&path).unwrap();
                    found.push((name.replace('\\', "/"), text));
                }
            }
        }
        found.sort();
        found
    }

    const COMPLETE: [(&str, &str); 7] = [
        ("LICENCIAS-DE-TERCEROS.txt", "las de otros"),
        ("LICENSE", "la nuestra"),
        ("conpty/OpenConsole.exe", "tres"),
        ("conpty/conpty.dll", "dos"),
        ("fonts/lilex/Lilex-Bold.ttf", "cuatro"),
        ("ghostty-vt.dll", "uno"),
        ("termigod.exe", "programa"),
    ];

    fn complete() -> Vec<(String, String)> {
        let pairs = COMPLETE.map(|(name, text)| (name.to_owned(), text.to_owned()));
        pairs.into()
    }

    #[test]
    fn va_lo_del_paquete_y_nada_mas() {
        let root = compiled("dist-completo");
        let folder = make(&root).unwrap();
        assert_eq!(folder, root.path().join("target").join("dist").join("app"));
        assert_eq!(contents(&folder), complete());
        assert_eq!(check(&folder, &fake()), Ok(()));
    }

    #[test]
    fn se_empieza_de_una_carpeta_vacia() {
        let root = compiled("dist-de-antes");
        for left in ["app/vieja.dll", "app.tmp/a-medias", "installer/viejo.exe"] {
            write(&directory(root.path()), left, b"x").unwrap();
        }
        make(&root).unwrap();
        // Tampoco queda el instalador que se hizo con lo de antes.
        let names = contents(&directory(root.path())).into_iter();
        let expected = COMPLETE.map(|(name, _)| format!("app/{name}"));
        assert_eq!(names.map(|(name, _)| name).collect::<Vec<_>>(), expected);
    }

    /// Abre un archivo como lo haría otro programa: en Windows, sin dejar que lo borren.
    fn open(file: &Path) -> fs::File {
        let mut options = fs::File::options();
        options.read(true);
        #[cfg(windows)]
        std::os::windows::fs::OpenOptionsExt::share_mode(&mut options, 1);
        options.open(file).unwrap()
    }

    /// A medio borrar, lo que quedara seguiría en su sitio y con su nombre.
    #[test]
    fn con_algo_abierto_no_se_toca_lo_de_antes() {
        let root = compiled("dist-abierto");
        let folder = make(&root).unwrap();
        write(root.path(), "target/release/termigod.exe", b"otro").unwrap();
        let opened = open(&folder.join("conpty/conpty.dll"));
        let result = make(&root);
        drop(opened);
        if cfg!(windows) {
            let error = result.unwrap_err();
            assert!(error.contains("sigue ahí el paquete de antes"), "{error}");
            assert_eq!(contents(&directory(root.path())).len(), COMPLETE.len());
            assert_eq!(contents(&folder), complete());
            make(&root).unwrap();
        }
        assert_eq!(fs::read(folder.join("termigod.exe")).unwrap(), b"otro");
    }

    /// Lo que quedó apartado la vez anterior, porque era un programa en marcha.
    #[test]
    fn lo_apartado_que_no_se_pudo_borrar_se_borra_a_la_siguiente() {
        let root = compiled("dist-apartado");
        make(&root).unwrap();
        let old = root.path().join("target").join("dist.old");
        write(&old, "app/termigod.exe", b"de hace dos").unwrap();
        make(&root).unwrap();
        assert!(!old.exists());
    }

    /// Si `target/dist` es un enlace, se quita él y no lo que hay al otro lado.
    #[test]
    fn un_enlace_en_su_sitio_se_quita_sin_seguirlo() {
        let root = compiled("dist-enlace");
        let other = root.path().join("otra");
        write(&other, "app/suyo.txt", b"x").unwrap();
        link_folder(&other, &directory(root.path()));
        let folder = make(&root).unwrap();
        assert_eq!(contents(&folder), complete());
        assert_eq!(
            contents(&other),
            [("app/suyo.txt".to_owned(), "x".to_owned())]
        );
    }

    #[test]
    fn si_falta_algo_no_queda_nada_ni_a_medias_ni_de_antes() {
        for (index, file) in [
            "target/release/termigod.exe",
            "target/release/ghostty-vt.dll",
            "target/release/conpty/OpenConsole.exe",
            "target/release/fonts/lilex/Lilex-Bold.ttf",
            "LICENSE",
        ]
        .into_iter()
        .enumerate()
        {
            let root = compiled(&format!("dist-falta-{index}"));
            make(&root).unwrap();
            fs::remove_file(root.path().join(file)).unwrap();
            let error = make(&root).unwrap_err();
            let name = file.rsplit('/').next().unwrap();
            assert!(error.contains(name) && error.contains("falta"), "{error}");
            assert!(!directory(root.path()).exists(), "{file}");
        }
    }

    #[test]
    fn una_biblioteca_o_una_letra_que_no_es_la_fijada_no_entra() {
        for (name, hash) in FAKE {
            let root = compiled("dist-hash");
            write(&root.path().join("target/release"), name, b"otra").unwrap();
            let error = make(&root).unwrap_err();
            assert!(error.contains(&format!("SHA-256 de `{name}`")), "{error}");
            assert!(error.contains(hash), "{error}");
            assert!(!directory(root.path()).exists());
        }
    }

    /// Entre juntarlo y hacer el instalador puede cambiar.
    #[test]
    fn un_paquete_cambiado_despues_no_pasa_y_se_dice_todo() {
        let root = compiled("dist-cambiado");
        let folder = make(&root).unwrap();
        write(&folder, "conpty/de-mas.dll", b"x").unwrap();
        write(&folder, "otra/cosa.txt", b"x").unwrap();
        write(&folder, "ghostty-vt.dll", b"cambiada").unwrap();
        write(&folder, "LICENCIAS-DE-TERCEROS.txt", b"").unwrap();
        fs::remove_file(folder.join("termigod.exe")).unwrap();
        let error = check(&folder, &fake()).unwrap_err();
        for problem in [
            "sobra `conpty/de-mas.dll`",
            "sobra la carpeta `otra`",
            "SHA-256 de `ghostty-vt.dll`",
            "`LICENCIAS-DE-TERCEROS.txt` está vacío",
            "`termigod.exe`: falta",
        ] {
            assert!(error.contains(problem), "{problem}: {error}");
        }
        assert_eq!(error.lines().count(), 6, "{error}");
        assert!(check(&root.path().join("no-existe"), &fake()).is_err());
    }

    #[test]
    fn si_faltan_licencias_solo_se_hace_para_probar_y_lo_dice_dentro() {
        let root = compiled("dist-licencias");
        let missing = licenses(&["una biblioteca", "otra"]);
        let error = assemble(root.path(), &fake(), &missing, false).unwrap_err();
        assert!(error.contains("dentro una biblioteca, otra"), "{error}");
        assert!(error.contains("--for-testing"), "{error}");
        assert!(!directory(root.path()).exists());

        let folder = assemble(root.path(), &fake(), &missing, true).unwrap();
        let mark = fs::read_to_string(folder.join("NO-REPARTIR.txt")).unwrap();
        assert!(mark.contains("No se puede repartir."), "{mark}");
        assert!(mark.ends_with("\n- una biblioteca\n- otra\n"), "{mark}");
        assert_eq!(contents(&folder).len(), COMPLETE.len() + 1);
    }

    /// Las bibliotecas que fija `native.rs`, y las dos letras con su licencia. Las letras, además,
    /// son las que hay en el repositorio.
    #[test]
    fn lo_fijado_son_las_bibliotecas_y_las_letras() {
        let pinned = pinned().unwrap();
        let names: Vec<_> = pinned.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names[..3], FAKE.map(|(name, _)| name)[..3]);
        for (family, letters) in [("ibm-plex-sans", "IBMPlexSans"), ("lilex", "Lilex")] {
            assert!(
                names.contains(&&*format!("fonts/{family}/OFL.txt")),
                "{names:?}"
            );
            let start = format!("fonts/{family}/{letters}-");
            let count = names.iter().filter(|name| name.starts_with(&start)).count();
            assert_eq!(count, 4, "{names:?}");
        }
        assert_eq!(names.len(), 13);
        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../crates/ui/tg-ui/assets");
        for (name, hash) in &pinned[3..] {
            let bytes = fs::read(assets.join(name)).unwrap();
            assert_eq!(sha256_hex(&bytes), *hash, "{name}");
        }
    }

    #[test]
    fn los_argumentos_que_no_entiende_se_dicen() {
        for args in [&["--otra"][..], &["--for-testing", "--for-testing"]] {
            let args: Vec<OsString> = args.iter().map(OsString::from).collect();
            let result = run(&cargo(), Path::new("no-existe"), &args);
            assert_eq!(result, Err(USAGE.to_owned()));
        }
    }
}
