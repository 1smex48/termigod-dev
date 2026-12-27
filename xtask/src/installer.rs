//! `cargo xtask installer`: hace el instalador de Windows con lo que dejó `cargo xtask dist`,
//! sin firmar. Queda en `target/dist/installer/`.
//!
//! Lo hace `vpk`, la herramienta de Velopack, y aquí está todo lo que se le dice: quién es el
//! programa, cómo se llama y para qué Windows es. Lo que se afirma de ella está leído en su
//! código, en la etiqueta `1.2.161`.
//!
//! **Ejecuta lo que baja**, como `build-ghostty`: `vpk` es un programa de .NET que se pide a
//! nuget.org. Se comprueba con el tamaño y el hash de `VPK` antes de instalarlo, y se instala
//! de esa copia y de ninguna otra fuente, en `target/vpk/` y no en el sistema. Hace falta .NET
//! 8, 9 o 10 con su SDK, y sin él no se baja nada. Lo lanza `.github/workflows/installer.yml`;
//! ni `check` ni ningún test baja ni ejecuta nada de esto.
//!
//! **La versión** es la que dice el propio programa, para que el instalador no pueda llevar
//! otra. La de una compilación sin `TERMIGOD_VERSION` es 0.0.0, y `vpk` no la admite.

use std::collections::BTreeSet;
use std::env;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::hashes::{Pinned, sha256_hex};
use crate::native::{self, Archive};
use crate::native_tools::{SystemTools, Tools};
use crate::{dist, icon};

const USAGE: &str = "uso: cargo xtask installer, sin argumentos";

/// Quién es el programa para Velopack, y **la carpeta en la que lo instala**, dentro de
/// `%LOCALAPPDATA%`.
///
/// No puede ser `Termigod`, que es donde la app guarda las disposiciones, las grabaciones y el
/// registro de fallos: al instalar encima y al desinstalar, Velopack borra la carpeta entera.
/// Cambiarlo cuando ya haya alguien con la app instalada es, para Velopack, otro programa.
///
/// De él saca Velopack el identificador que pone en el acceso directo, `velopack.TermigodApp`
/// (`GetAppUserModelId`, en `src/lib-csharp/Util/CoreUtil.cs`), y la app tiene que presentarse con
/// ese mismo: es el de `crates/bins/tg-app/src/alerts.rs`. Lo mira un test, y el guion que prueba el
/// instalador, en el acceso directo de verdad.
const PACK_ID: &str = "TermigodApp";
/// Cómo se llama en el menú Inicio y en la lista de aplicaciones instaladas.
const TITLE: &str = "Termigod";
/// De quién es, en esa misma lista.
const AUTHORS: &str = "Termigod";
/// La plataforma y el Windows más antiguo (nota 0003, «Decisiones (2026-12-17)», punto 4).
///
/// Va escrito dentro del instalador, pero Velopack 1.2.161 no lo hace cumplir: de la versión
/// solo compara el 10.0 y no la build (`is_os_version_or_greater_internal`, en
/// `src/bins/src/windows/util.rs`), así que en un Windows 10 también se instala.
const RUNTIME: &str = "win10.0.26100-x64";
/// Dónde deja accesos directos: solo en el menú Inicio, y no en el escritorio.
const SHORTCUTS: &str = "StartMenuRoot";

/// La versión de `vpk`. Lo que hace tiene que casar con el Velopack que lleve la app cuando se
/// actualice sola.
pub const VPK_VERSION: &str = "1.2.161";
/// Su paquete. El tamaño y el hash son los de los metadatos de nuget.org, leídos el
/// 2026-12-25.
const VPK: Archive = Archive {
    file_name: "vpk.1.2.161.nupkg",
    url: "https://api.nuget.org/v3-flatcontainer/vpk/1.2.161/vpk.1.2.161.nupkg",
    size: 146_897_348,
    hash: Pinned::Sha512Base64(concat!(
        "NZ9I8Fbwlz4bHPlxvWeGKx3TXCEUf4AdPHhUHidppgM3",
        "CKVt1bGAHHrdBjCjY0S1uokpl60vA889wAzO2/ixmw==",
    )),
};

/// De dónde se instala `vpk`: solo de la carpeta en la que se ha bajado, vista desde la de este
/// archivo. Sin el `clear` valdrían también las fuentes de la máquina, y la primera es nuget.org.
const SOURCES: &str = "\
<?xml version=\"1.0\" encoding=\"utf-8\"?>
<configuration>
  <packageSources>
    <clear />
    <add key=\"vpk\" value=\"download\" />
  </packageSources>
</configuration>
";

pub fn run(root: &Path, args: &[OsString]) -> Result<(), String> {
    if !args.is_empty() {
        return Err(USAGE.to_owned());
    }
    if !native::supported(env::consts::OS, env::consts::ARCH) {
        println!("installer: hoy solo hay instalador para Windows x64; aquí no se hace nada");
        return Ok(());
    }
    let app = dist::app(root);
    dist::check(&app, &dist::pinned()?)
        .map_err(|error| format!("{error}\nHaz antes el paquete con `cargo xtask dist`"))?;
    let version = version_of(&app.join(dist::PROGRAM))?;
    let download = |url: &str, size| SystemTools.download(url, size);
    let vpk = install_vpk(&root.join("target").join("vpk"), &VPK, launch, download)?;
    let output = dist::directory(root).join("installer");
    let icon = root.join(icon::FILE);
    let (installer, bytes) = pack(&vpk, &app, &icon, &output, &version, launch)?;
    println!(
        "installer: Termigod {version}, sin firmar, en {}\n  {} bytes, SHA-256 {}",
        installer.display(),
        bytes.len(),
        sha256_hex(&bytes)
    );
    Ok(())
}

/// La versión que dice el programa, con la salida en una tubería: sin quien lo lea, abriría una
/// ventana (nota 0014, punto 3).
fn version_of(program: &Path) -> Result<String, String> {
    let output = Command::new(program)
        .arg("--version")
        .output()
        .map_err(|error| format!("no se pudo ejecutar {}: {error}", program.display()))?;
    if !output.status.success() {
        return Err(format!("{} falló ({})", program.display(), output.status));
    }
    parse_version(&String::from_utf8_lossy(&output.stdout))
}

fn parse_version(text: &str) -> Result<String, String> {
    let version = text
        .trim_end()
        .strip_prefix("Termigod ")
        .filter(|version| !version.is_empty() && !version.contains(char::is_whitespace))
        .ok_or_else(|| {
            format!(
                "el programa no dice su versión, sino «{}»",
                text.escape_debug()
            )
        })?;
    if version == "0.0.0" {
        return Err(
            "la app está compilada sin versión, y el instalador necesita una. Ponla en la \
             variable TERMIGOD_VERSION, como 0.1.0-dev.5, y vuelve a compilarla"
                .to_owned(),
        );
    }
    Ok(version.to_owned())
}

/// Instala `vpk` en `folder` y dice dónde queda. `launch` es la función de ese nombre, y en los
/// tests, otra que no ejecuta nada.
fn install_vpk(
    folder: &Path,
    vpk: &Archive,
    launch: impl Fn(&Path, &[OsString]) -> Result<(), String>,
    download: impl FnOnce(&str, u64) -> Result<Vec<u8>, String>,
) -> Result<PathBuf, String> {
    let dotnet = Path::new("dotnet");
    // Antes de bajar 147 MB que no se podrían instalar. Con .NET y sin su SDK, también falla.
    launch(dotnet, &["--version".into()])
        .map_err(|error| format!("hace falta el SDK de .NET, 8, 9 o 10, y no está: {error}"))?;
    download_vpk(&folder.join("download"), vpk, download)?;
    let sources = folder.join("nuget.config");
    fs::write(&sources, SOURCES)
        .map_err(|error| format!("no se pudo escribir {}: {error}", sources.display()))?;
    let tool = folder.join("tool");
    // Si ya estuviera, `dotnet` fallaría.
    native::remove(&tool)?;
    launch(dotnet, &install_arguments(&tool, &sources))?;
    Ok(tool.join("vpk.exe"))
}

/// Deja en `folder` el paquete de `vpk`, y nada más: `dotnet` instala de lo que haya en ella.
/// El que ya está y es el bueno no se vuelve a bajar.
fn download_vpk(
    folder: &Path,
    vpk: &Archive,
    download: impl FnOnce(&str, u64) -> Result<Vec<u8>, String>,
) -> Result<(), String> {
    let file = folder.join(vpk.file_name);
    let is_good =
        native::read_regular(&file).is_ok_and(|bytes| native::check_archive(vpk, &bytes).is_ok());
    if is_good && native::unexpected_files(folder, &BTreeSet::from([vpk.file_name])).is_empty() {
        println!("installer: {} ya está bajado y es el fijado", vpk.file_name);
        return Ok(());
    }
    native::remove(folder)?;
    println!("installer: se pide {} ({} bytes)", vpk.url, vpk.size);
    let bytes = download(vpk.url, vpk.size)?;
    native::check_archive(vpk, &bytes)?;
    fs::create_dir_all(folder)
        .and_then(|()| fs::write(&file, bytes))
        .map_err(|error| format!("no se pudo escribir {}: {error}", file.display()))
}

fn install_arguments(tool: &Path, sources: &Path) -> Vec<OsString> {
    let words = ["tool", "install", "vpk", "--version", VPK_VERSION];
    let mut arguments = words.map(OsString::from).to_vec();
    arguments.extend(["--tool-path".into(), tool.into()]);
    arguments.extend(["--configfile".into(), sources.into()]);
    arguments
}

/// Hace el instalador en `output`, y dice dónde queda y qué lleva dentro.
fn pack(
    vpk: &Path,
    app: &Path,
    icon: &Path,
    output: &Path,
    version: &str,
    launch: impl Fn(&Path, &[OsString]) -> Result<(), String>,
) -> Result<(PathBuf, Vec<u8>), String> {
    // Con lo de antes delante, `vpk` pregunta si se sigue o hace una actualización a medias.
    native::remove(output)?;
    launch(vpk, &pack_arguments(app, icon, output, version))?;
    let installer = output.join(format!("{PACK_ID}-win-Setup.exe"));
    let bytes = native::read_regular(&installer)
        .map_err(|problem| format!("`vpk` no ha dejado {}: {problem}", installer.display()))?;
    Ok((installer, bytes))
}

/// Lo que se le pide a `vpk`. Lo que falta aquí es lo de serie (ver `is_vpk_variable`), y una cosa
/// es a propósito: no se le da con qué firmar. El icono es el del instalador y el de `Update.exe`,
/// que es el que desinstala; el acceso directo usa el que lleva el programa.
fn pack_arguments(app: &Path, icon: &Path, output: &Path, version: &str) -> Vec<OsString> {
    let options: [(&str, &OsStr); 10] = [
        ("--packId", PACK_ID.as_ref()),
        ("--packVersion", version.as_ref()),
        ("--packDir", app.as_ref()),
        ("--mainExe", dist::PROGRAM.as_ref()),
        ("--packTitle", TITLE.as_ref()),
        ("--packAuthors", AUTHORS.as_ref()),
        ("--icon", icon.as_ref()),
        ("--runtime", RUNTIME.as_ref()),
        ("--shortcuts", SHORTCUTS.as_ref()),
        ("--outputDir", output.as_ref()),
    ];
    let mut arguments = vec![OsString::from("pack")];
    for (name, value) in options {
        arguments.extend([name.into(), value.to_owned()]);
    }
    // Sin la versión que se usa sin instalar, y sin preguntar a nuget.org si hay otro `vpk`.
    arguments.extend(["--noPortable".into(), "--skip-updates".into()]);
    arguments
}

/// Ejecuta `program` con su salida a la vista.
fn launch(program: &Path, arguments: &[OsString]) -> Result<(), String> {
    let name = program.file_stem().unwrap_or_default().display();
    let status = command(program, arguments, env::vars_os().map(|(name, _)| name))
        .status()
        .map_err(|error| format!("no se pudo ejecutar `{name}`: {error}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!(
            "`{name}` falló ({status}). Su mensaje está justo encima"
        ))
    }
}

/// `program` con el entorno de `xtask`, cuyas variables se llaman `names`, menos las de `vpk`.
fn command(
    program: &Path,
    arguments: &[OsString],
    names: impl IntoIterator<Item = OsString>,
) -> Command {
    let mut command = Command::new(program);
    command
        .args(arguments)
        // `dotnet` manda datos de uso a Microsoft si no se le dice que no.
        .env("DOTNET_CLI_TELEMETRY_OPTOUT", "1")
        .env("DOTNET_NOLOGO", "1");
    for name in names.into_iter().filter(|name| is_vpk_variable(name)) {
        command.env_remove(name);
    }
    command
}

/// `true` si `vpk` lee de esa variable una opción que no se le da. `VPK_EXCLUDE`, por ejemplo,
/// dejaría archivos fuera del instalador sin que se viera en ningún sitio.
fn is_vpk_variable(name: &OsStr) -> bool {
    // Windows no distingue las mayúsculas.
    let name = name.to_string_lossy().to_ascii_uppercase();
    name.starts_with("VPK_")
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use tg_settings::{Os, recordings_dir, settings_file};

    use super::*;
    use crate::testing::{TempFolder, cargo};

    /// Un archivo del repositorio.
    fn source(path: &str) -> String {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        fs::read_to_string(root.join(path)).unwrap()
    }

    fn workflow() -> String {
        source(".github/workflows/installer.yml")
    }

    fn script() -> String {
        source(".github/scripts/probar-instalador.ps1")
    }

    /// Lo que Velopack borra al desinstalar no puede ser lo que la app guarda. Las disposiciones
    /// están junto a las grabaciones (`tg_core::layouts_dir`), y `crash.log`, junto a ellas.
    #[test]
    fn el_instalador_no_usa_la_carpeta_de_los_datos() {
        // De Windows también en los demás sistemas: con otras, `tg-settings` dice que faltan.
        let (local, roaming) = (r"C:\u\Local", r"C:\u\Roaming");
        let var = |name: &str| match name {
            "LOCALAPPDATA" => Some(local.into()),
            "APPDATA" => Some(roaming.into()),
            _ => None,
        };
        let recordings = recordings_dir(Os::Windows, var).unwrap();
        let settings = settings_file(Os::Windows, var).unwrap();
        for (file, base) in [(&recordings, local), (&settings, roaming)] {
            let inside = file.strip_prefix(base).unwrap();
            let folder = inside.iter().next().unwrap().to_string_lossy();
            // Windows no distingue las mayúsculas.
            assert!(!folder.eq_ignore_ascii_case(PACK_ID), "{folder}");
            // Es la que guarda el guion que prueba el instalador, para ver que sigue ahí.
            assert_eq!(folder, "Termigod");
        }
        // Al instalar encima, Velopack aparta la carpeta con otra extensión: con un punto en el
        // nombre, lo de detrás se perdería.
        assert!(PACK_ID.chars().all(|letter| letter.is_ascii_alphanumeric()));
    }

    #[test]
    fn a_vpk_se_le_dice_todo_y_no_se_le_pide_nada_de_mas() {
        let [app, icon, output] = ["la app", "i.ico", "fuera"].map(Path::new);
        let arguments = pack_arguments(app, icon, output, "0.1.0-dev.5");
        let expected = "pack|--packId|TermigodApp|--packVersion|0.1.0-dev.5|--packDir|la app|\
                        --mainExe|termigod.exe|--packTitle|Termigod|--packAuthors|Termigod|\
                        --icon|i.ico|--runtime|win10.0.26100-x64|--shortcuts|StartMenuRoot|--outputDir|fuera|\
                        --noPortable|--skip-updates";
        assert_eq!(arguments.join("|".as_ref()), expected);
    }

    /// La app se presenta con el identificador y el nombre del acceso directo. Con otros, en la
    /// barra de tareas saldrían dos iconos, y los avisos del sistema no serían suyos.
    #[test]
    fn la_app_dice_que_es_la_del_acceso_directo() {
        let alerts = source("crates/bins/tg-app/src/alerts.rs");
        let line =
            format!("const INSTALLED: (&str, &str) = (\"velopack.{PACK_ID}\", \"{TITLE}\");");
        assert!(alerts.lines().any(|found| found == line), "{line}");
        // Con una versión que se niega a empaquetar, dice que es otra.
        assert!(alerts.contains("if version == \"0.0.0\" {\n        DEVELOPMENT\n"));
        assert!(parse_version("Termigod 0.0.0\n").is_err());
    }

    #[test]
    fn vpk_se_instala_de_lo_bajado_y_de_ninguna_otra_fuente() {
        let arguments = install_arguments("t".as_ref(), "n".as_ref());
        let expected = "tool|install|vpk|--version|1.2.161|--tool-path|t|--configfile|n";
        assert_eq!(arguments.join("|".as_ref()), expected);
        let sources: Vec<&str> = SOURCES.lines().map(str::trim).collect();
        let clear = sources.iter().position(|line| *line == "<clear />");
        let added: Vec<usize> = (0..sources.len())
            .filter(|index| sources[*index].starts_with("<add "))
            .collect();
        assert!(
            clear.is_some_and(|clear| added == [clear + 1]),
            "{sources:?}"
        );
        assert!(sources.contains(&"<add key=\"vpk\" value=\"download\" />"));
    }

    #[test]
    fn el_paquete_de_vpk_esta_bien_escrito() {
        assert_eq!(VPK.file_name, format!("vpk.{VPK_VERSION}.nupkg"));
        assert!(
            VPK.url
                .ends_with(&format!("/vpk/{VPK_VERSION}/{}", VPK.file_name))
        );
        assert_eq!(crate::native_tools::allowed_url(VPK.url), Ok(()));
        assert_eq!(VPK.hash.expected().len(), 88);
    }

    /// Un paquete de mentira, que lleva dentro «uno».
    const FAKE: Archive = Archive {
        file_name: "vpk.nupkg",
        url: "https://example.invalid/vpk.nupkg",
        size: 3,
        hash: Pinned::Sha256Hex("bf0ec3694e122e067d9964a38ec7d8415781df4b24f442ad767b4621fb98f8c5"),
    };

    #[test]
    fn vpk_se_baja_una_vez_y_solo_vale_el_fijado() {
        let folder = TempFolder::new("vpk");
        let download = folder.path().join("download");
        let asked = Cell::new(0);
        let get = |answer: &'static [u8]| {
            let asked = &asked;
            move |url: &str, limit: u64| {
                assert_eq!((url, limit), (FAKE.url, 3));
                asked.set(asked.get() + 1);
                Ok(answer.to_vec())
            }
        };
        let file = download.join("vpk.nupkg");

        for wrong in [&b"dos"[..], b"largo", b""] {
            let error = download_vpk(&download, &FAKE, get(wrong)).unwrap_err();
            assert!(error.contains("se descarta"), "{error}");
            assert!(!download.exists());
        }
        download_vpk(&download, &FAKE, get(b"uno")).unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"uno");
        assert_eq!(asked.replace(0), 4);

        // Está y es el bueno.
        download_vpk(&download, &FAKE, get(b"uno")).unwrap();
        assert_eq!(asked.get(), 0);

        // Lo que traiga la caché se mira igual, también si hay otro al lado.
        fs::write(&file, "dos").unwrap();
        download_vpk(&download, &FAKE, get(b"uno")).unwrap();
        assert_eq!(
            (asked.replace(0), fs::read(&file).unwrap()),
            (1, b"uno".to_vec())
        );
        fs::write(download.join("otro.nupkg"), "uno").unwrap();
        download_vpk(&download, &FAKE, get(b"uno")).unwrap();
        assert_eq!(asked.get(), 1);
        assert!(!download.join("otro.nupkg").exists());
    }

    #[test]
    fn sin_net_no_se_baja_nada() {
        let folder = TempFolder::new("vpk-sin-net");
        let launch = |program: &Path, arguments: &[OsString]| {
            assert_eq!(
                (program, arguments),
                ("dotnet".as_ref(), &["--version".into()][..])
            );
            Err("no se pudo ejecutar `dotnet`".to_owned())
        };
        let download = |_: &str, _| unreachable!("se ha bajado");
        let error = install_vpk(folder.path(), &FAKE, launch, download).unwrap_err();
        assert!(error.contains("SDK de .NET"), "{error}");
        assert!(error.ends_with("no se pudo ejecutar `dotnet`"), "{error}");
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 0);
    }

    #[test]
    fn con_net_se_baja_y_se_instala_en_su_carpeta() {
        let folder = TempFolder::new("vpk-con-net");
        let tool = folder.path().join("tool");
        // La de antes: con ella delante, `dotnet` fallaría.
        fs::create_dir(&tool).unwrap();
        let asked = RefCell::new(Vec::new());
        let launch = |program: &Path, arguments: &[OsString]| {
            assert_eq!(program, Path::new("dotnet"));
            asked.borrow_mut().push(arguments[0].clone());
            if arguments[0] == "tool" {
                let sources = folder.path().join("nuget.config");
                assert_eq!(fs::read_to_string(&sources).unwrap(), SOURCES);
                assert_eq!(arguments, install_arguments(&tool, &sources));
                assert!(folder.path().join("download/vpk.nupkg").exists());
                assert!(!tool.exists());
            }
            Ok(())
        };
        let vpk = install_vpk(folder.path(), &FAKE, launch, |_, _| Ok(b"uno".to_vec()));
        assert_eq!(vpk, Ok(tool.join("vpk.exe")));
        assert_eq!(asked.into_inner(), ["--version", "tool"]);
    }

    /// Lo que hace las veces de `launch`.
    type Launch<'a> = &'a dyn Fn(&Path, &[OsString]) -> Result<(), String>;

    #[test]
    fn el_instalador_de_antes_no_pasa_por_el_nuevo() {
        let folder = TempFolder::new("installer-hecho");
        let output = folder.path().join("installer");
        let file = output.join("TermigodApp-win-Setup.exe");
        let before = || {
            fs::create_dir_all(&output).unwrap();
            fs::write(&file, "de antes").unwrap();
        };
        let [vpk, app, icon] = ["vpk", "app", "i.ico"].map(Path::new);
        let make = |launch: Launch<'_>| pack(vpk, app, icon, &output, "1.0.0", launch);

        before();
        let made = make(&|program, arguments| {
            assert_eq!(program, Path::new("vpk"));
            assert_eq!(arguments, pack_arguments(app, icon, &output, "1.0.0"));
            assert!(!output.exists());
            fs::create_dir(&output).unwrap();
            fs::write(&file, "nuevo").unwrap();
            Ok(())
        });
        assert_eq!(made, Ok((file.clone(), b"nuevo".to_vec())));

        before();
        let error = make(&|_, _| Ok(())).unwrap_err();
        assert!(
            error.contains("no ha dejado") && error.contains("falta"),
            "{error}"
        );
        before();
        assert_eq!(make(&|_, _| Err("mal".to_owned())), Err("mal".to_owned()));
        assert!(!file.exists());
    }

    #[test]
    fn si_un_programa_falla_o_no_esta_se_nota() {
        let cargo = cargo();
        assert_eq!(launch(cargo.as_ref(), &["--version".into()]), Ok(()));
        let error = launch(cargo.as_ref(), &["--opcion-que-no-existe".into()]).unwrap_err();
        assert!(error.starts_with("`cargo` falló"), "{error}");
        let error = launch("un-programa-que-no-existe".as_ref(), &[]).unwrap_err();
        assert!(error.starts_with("no se pudo ejecutar"), "{error}");
    }

    /// `vpk` toma de ellas las opciones que no se le dan.
    #[test]
    fn las_variables_de_vpk_no_le_llegan() {
        let names = ["VPK_EXCLUDE", "vpk_channel", "PATH", "VPK", "MI_VPK_X"];
        let command = command("vpk".as_ref(), &[], names.map(OsString::from));
        let removed = command.get_envs().filter(|(_, value)| value.is_none());
        let mut removed: Vec<_> = removed.map(|(name, _)| name).collect();
        removed.sort();
        assert_eq!(removed, ["VPK_EXCLUDE", "vpk_channel"]);
        let set = command
            .get_envs()
            .filter_map(|(name, value)| Some((name, value?)));
        assert!(
            set.into_iter()
                .any(|pair| { pair == ("DOTNET_CLI_TELEMETRY_OPTOUT".as_ref(), "1".as_ref()) })
        );
    }

    #[test]
    fn la_version_es_la_que_dice_el_programa() {
        for text in ["Termigod 0.1.0-dev.5\n", "Termigod 0.1.0-dev.5\r\n"] {
            assert_eq!(parse_version(text), Ok("0.1.0-dev.5".to_owned()));
        }
        for text in ["", "Termigod", "Termigod \n", "Otro 1.0.0", "Termigod 1 2"] {
            let error = parse_version(text).unwrap_err();
            assert!(error.contains("no dice su versión"), "{error}");
        }
        let error = parse_version("Termigod 0.0.0\n").unwrap_err();
        assert!(error.contains("TERMIGOD_VERSION"), "{error}");
    }

    #[test]
    fn sin_paquete_o_con_argumentos_no_se_hace_nada() {
        let folder = TempFolder::new("installer-sin-paquete");
        assert_eq!(run(folder.path(), &["x".into()]), Err(USAGE.to_owned()));
        let result = run(folder.path(), &[]);
        if native::supported(env::consts::OS, env::consts::ARCH) {
            assert!(result.unwrap_err().ends_with("con `cargo xtask dist`"));
        } else {
            assert_eq!(result, Ok(()));
        }
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 0);
    }

    /// Las órdenes del workflow, en orden.
    fn commands(workflow: &str) -> Vec<&str> {
        let lines = workflow.lines().map(str::trim);
        lines
            .filter_map(|line| line.strip_prefix("run: "))
            .collect()
    }

    #[test]
    fn el_workflow_hace_los_pasos_en_orden_y_solo_esos() {
        assert_eq!(
            commands(&workflow()),
            [
                "rustup toolchain install",
                "cargo build --locked --package xtask",
                "./target/debug/xtask fetch-native",
                "cargo build --locked --package tg-app --release",
                "./target/debug/xtask dist --for-testing",
                "./target/debug/xtask installer",
                "./.github/scripts/probar-instalador.ps1 -Version $env:TERMIGOD_VERSION",
            ]
        );
    }

    #[test]
    fn el_workflow_solo_se_lanza_a_mano_y_solo_lee() {
        let workflow = workflow();
        let lines: Vec<&str> = workflow
            .lines()
            .filter(|line| !line.trim_start().starts_with('#') && !line.is_empty())
            .collect();
        let after = |start: &str| {
            let start = lines.iter().position(|line| *line == start).unwrap();
            let inside = lines[start + 1..].iter();
            let inside = inside.take_while(|line| line.starts_with(' '));
            inside.map(|line| line.trim()).collect::<Vec<_>>()
        };
        assert_eq!(after("on:"), ["workflow_dispatch:"]);
        assert_eq!(after("permissions:"), ["contents: read"]);
        assert_eq!(workflow.matches("permissions:").count(), 1);
        assert!(lines.contains(&"    runs-on: windows-2025"));
        assert!(
            lines
                .iter()
                .any(|line| line.starts_with("    timeout-minutes: "))
        );
        assert!(!workflow.contains("secrets.") && !workflow.contains("continue-on-error"));
        assert!(lines.contains(&"          persist-credentials: false"));
    }

    #[test]
    fn el_workflow_y_el_guion_nombran_lo_que_se_declara_aqui() {
        let workflow = workflow();
        let has = |line: &str| workflow.lines().any(|found| found.trim() == line);
        assert!(has("path: target/vpk/download"));
        assert!(has(&format!("key: vpk-{VPK_VERSION}")));
        // Antes de usarla.
        assert!(workflow.find("key: vpk-") < workflow.find("xtask installer"));

        let script = script();
        for line in [
            format!("$packId = '{PACK_ID}'"),
            format!("$title = '{TITLE}'"),
            format!("$authors = '{AUTHORS}'"),
            format!("$appId = 'velopack.{PACK_ID}'"),
        ] {
            assert!(script.lines().any(|found| found == line), "{line}");
        }
    }

    /// Lo que dice un paso del workflow debajo de su nombre, sin los comentarios.
    fn step<'a>(workflow: &'a str, name: &str) -> Vec<&'a str> {
        let name = format!("- name: {name}");
        let lines = workflow.lines().map(str::trim);
        let after = lines.skip_while(|line| *line != name).skip(1);
        let step = after.take_while(|line| !line.starts_with("- ") && !line.is_empty());
        step.filter(|line| !line.starts_with('#')).collect()
    }

    /// En un repositorio público, lo que se guarda en una ejecución lo baja cualquiera, y
    /// mientras falten licencias eso no se puede. Que no lo suba ninguna acción lo mira también un
    /// test de `main.rs`.
    #[test]
    fn el_workflow_prueba_el_instalador_siempre_y_no_lo_guarda() {
        let workflow = workflow();
        let written = || {
            let lines = workflow.lines().map(str::trim);
            lines.filter(|line| !line.starts_with('#'))
        };
        for part in ["upload", "target/dist", "Setup", "gh "] {
            assert!(written().all(|line| !line.contains(part)), "{part}");
        }
        // Lo único que se guarda es `vpk`, en una caché.
        let kept: Vec<&str> = written()
            .filter(|line| line.starts_with("path: "))
            .collect();
        assert_eq!(kept, ["path: target/vpk/download"]);
        assert_eq!(
            step(&workflow, "Probar el instalador"),
            [
                "timeout-minutes: 15",
                "run: ./.github/scripts/probar-instalador.ps1 -Version $env:TERMIGOD_VERSION",
            ]
        );
        // Ningún paso se salta.
        let mut lines = written().map(|line| line.trim_start_matches("- "));
        assert!(lines.all(|line| !line.starts_with("if:")));
    }

    /// Lo que comprueba el guion, línea a línea y sin los mensajes: aquí no se puede ejecutar, y
    /// sin una de ellas el instalador pasaría la prueba sin que nadie lo mirase.
    #[test]
    fn el_guion_no_deja_de_mirar_nada() {
        let script = script();
        let starts = [
            "Assert",
            "Invoke-",
            "$ErrorAction",
            "Set-StrictMode",
            "throw",
            "if ($env:",
            "$installed = ",
            "$different = ",
            "$left = ",
        ];
        let found = script.lines().map(str::trim);
        let found: Vec<&str> = found
            .filter(|line| starts.iter().any(|start| line.starts_with(start)))
            .collect();
        let expected = [
            "$ErrorActionPreference = 'Stop'",
            "Set-StrictMode -Version Latest",
            // En la máquina de nadie: desinstala lo que haya.
            "if ($env:GITHUB_ACTIONS -ne 'true') {",
            "throw 'Este guion instala y desinstala Termigod",
            // El instalador y el desinstalador.
            "Assert $finished ",
            "Assert ($process.ExitCode -eq 0) \"$File ",
            "Assert ($text -match 'Hook executed successfully') ",
            // La app.
            "throw \"termigod $Arguments no acaba",
            "Assert ($process.ExitCode -eq 0) \"termigod ",
            // Lo instalado.
            r"$installed = Get-Contents $current | Where-Object { $_ -notmatch ' sq\.version$' }",
            "$different = Compare-Object @(Get-Contents $app) @($installed)",
            "Assert (-not $different) ",
            "Assert (Test-Path (Join-Path $root 'Update.exe')) ",
            "Assert ($said -ceq \"Termigod $Version\") ",
            "Assert ($said -eq '') ",
            "Assert (Test-Path $shortcut) ",
            "Assert ($identity -ceq $appId) ",
            "Assert (-not (Test-Path $desktop)) ",
            "Assert ($registered.DisplayName -ceq $title) ",
            "Assert ($registered.Publisher -ceq $authors) ",
            // Los datos del usuario.
            "Assert ($files.Count -eq 1 -and (Get-Content -Raw $saved) -ceq $content) ",
            // Los pasos.
            "Assert (-not (Test-Path $path)) ",
            "Invoke-Installer $setup @()",
            "Assert-Installed",
            "Assert-DataUntouched",
            "Invoke-Installer $setup @()",
            "Assert (-not (Test-Path $leftover)) ",
            "Assert-Installed",
            "Assert-DataUntouched",
            "Invoke-Installer (Join-Path $root 'Update.exe') @('--uninstall')",
            "$left = @(Get-ChildItem $local -Force -Filter \"$packId*\")",
            "Assert ($left.Count -eq 0) ",
            "Assert (-not (Test-Path $shortcut)) ",
            "Assert (-not (Test-Path $entry)) ",
            "Assert-DataUntouched",
        ];
        for (found, expected) in found.iter().zip(expected) {
            assert!(
                found.starts_with(expected),
                "«{found}» en el sitio de «{expected}»"
            );
        }
        assert_eq!(found.len(), expected.len());
        assert!(script.contains("    if (-not $Condition) { throw $Message }\n"));
        for hook in ["install", "updated", "obsolete", "uninstall"] {
            assert!(script.contains(&format!("'{hook}'")), "{hook}");
        }
    }

    /// `0.1.0-dev.N`, con N el número de la ejecución: ordena entre ellas, y antes que las
    /// nocturnas (`0.1.0-nightly.FECHA`) y que la 0.1.0 (nota 0014, punto 22).
    #[test]
    fn la_version_del_workflow_es_de_la_siguiente_y_sube_en_cada_ejecucion() {
        let workflow = workflow();
        let version = workflow
            .lines()
            .find_map(|line| line.strip_prefix("  TERMIGOD_VERSION: "))
            .unwrap();
        let next = version
            .strip_suffix("-dev.${{ github.run_number }}")
            .unwrap();
        let numbers = |text: &str| -> Vec<u32> {
            text.split('.').map(|part| part.parse().unwrap()).collect()
        };
        assert_eq!(numbers(next).len(), 3);
        assert!(numbers(next) > numbers(env!("CARGO_PKG_VERSION")), "{next}");
    }
}
