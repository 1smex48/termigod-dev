//! Lo que `cargo xtask build-ghostty` hace fuera de este proceso (ver
//! `build_ghostty.rs`): descargar Zig con `curl`, listarlo y sacarlo con
//! `tar`, traer el código de Ghostty con `git` y compilar con `zig build`.
//!
//! A diferencia de `native_tools.rs`, aquí sí se ejecuta lo descargado: Zig,
//! y con él el `build.zig` de Ghostty y las dependencias que fija su
//! `build.zig.zon`, que Zig descarga y comprueba por su cuenta. Por eso el
//! comando solo corre en los runners de CI de Linux y de macOS, y antes de
//! ejecutar nada `build_ghostty.rs` ha comprobado el SHA-256 de Zig, las
//! entradas de su archivo y el commit del código.
//!
//! Reglas que cumple este archivo, cada una con su test:
//!
//! - La descarga es la de `fetch-native` (`native_tools::curl_download`),
//!   con `ziglang.org` como único host.
//! - `git` solo habla HTTPS con `github.com` (`protocol.allow=never` salvo
//!   `https`), no sigue redirecciones, no pregunta nada, no lee la
//!   configuración del sistema ni la de quien lo ejecuta, no copia plantillas
//!   ni ejecuta ganchos, y trae un solo commit, sin etiquetas
//!   (`git_arguments`).
//! - `tar` corre con `LC_ALL=C` y sin las variables que le añaden opciones
//!   (`TAR_OPTIONS` en el de GNU y `TAR_READER_OPTIONS` en el de libarchive),
//!   y saca Zig en la carpeta que se le da (`-C`), no en la actual.
//! - `git` corre sin ninguna variable `GIT_*` de quien lo ejecuta y con
//!   `GIT_CONFIG_NOSYSTEM=1`, `GIT_CONFIG_GLOBAL=/dev/null` y
//!   `GIT_TERMINAL_PROMPT=0`, y el commit traído se lee de `HEAD`. Zig corre
//!   sin ninguna `ZIG_*`, salvo las dos de caché que se le ponen a
//!   `zig build` (`clean_environment`).
//! - Un `zig build` que acaba mal es un error (`build_finished`).
//!
//! Los tests prueban las órdenes tal como se construyen (las funciones que
//! acaban en `_command`) con unas variables de entorno inventadas. Los
//! métodos de `SystemBuildTools`, que las lanzan con el entorno de verdad
//! (`environment_names`) y pasan su estado a `build_finished`, no tienen
//! test: harían falta los programas de verdad. Se vigilan al revisar.
//!
//! Los programas se buscan por su nombre en el `PATH`, salvo Zig, que se
//! lanza por la ruta en que se sacó. No se vigila qué programa hay detrás de
//! `curl`, `tar` y `git`: lo que bajan se comprueba después con lo fijado, y
//! el commit con `git rev-parse` (si `git` mintiera, el SHA-256 de la
//! licencia y de las cabeceras lo diría).

use std::ffi::OsString;
use std::path::Path;
use std::process::{Command, ExitStatus, Stdio};

use crate::build_ghostty::{
    BuildTools, DEPENDENCY_HOSTS, SOURCE_HOSTS, TarListing, ZIG_HOSTS, ZigBuild,
};
use crate::native_tools::{allowed_url_in, curl_download, excerpt};

/// Los programas, por su nombre.
const TAR: &str = "tar";
const GIT: &str = "git";

/// Lo que se le pone delante a cada orden de `git`: sin ganchos, sin otro
/// protocolo que HTTPS y sin seguir redirecciones.
const GIT_CONFIG: [&str; 10] = [
    "-c",
    "core.hooksPath=/dev/null",
    "-c",
    "protocol.allow=never",
    "-c",
    "protocol.https.allow=always",
    "-c",
    "http.followRedirects=false",
    "-c",
    "advice.detachedHead=false",
];

/// Las variables que se le ponen a `git`: ni la configuración del sistema ni
/// la de quien lo ejecuta, y ninguna pregunta.
const GIT_ENVIRONMENT: [(&str, &str); 3] = [
    ("GIT_CONFIG_NOSYSTEM", "1"),
    ("GIT_CONFIG_GLOBAL", "/dev/null"),
    ("GIT_TERMINAL_PROMPT", "0"),
];

/// Las variables con las que los dos `tar` toman opciones del entorno.
const TAR_OPTION_VARIABLES: [&str; 2] = ["TAR_OPTIONS", "TAR_READER_OPTIONS"];

/// Las herramientas de verdad.
pub struct SystemBuildTools;

impl BuildTools for SystemBuildTools {
    fn download(&mut self, url: &str, limit: u64) -> Result<Vec<u8>, String> {
        curl_download(url, limit, &ZIG_HOSTS)
    }

    fn tar_list(&mut self, archive: &Path) -> Result<TarListing, String> {
        tar_list(archive, "Zig")
    }

    fn tar_extract(&mut self, archive: &Path, into: &Path) -> Result<(), String> {
        tar_extract(archive, into, "Zig")
    }

    fn zig_version(&mut self, zig: &Path) -> Result<String, String> {
        let mut command = zig_version_command(zig, environment_names());
        run_captured(&mut command, "preguntar la versión de Zig")
    }

    fn git_fetch(&mut self, url: &str, commit: &str, into: &Path) -> Result<(), String> {
        allowed_url_in(url, &SOURCE_HOSTS)?;
        for step in git_fetch_steps(url, commit) {
            let mut command = git_command(into, &step, environment_names());
            run_captured(&mut command, "traer el código de Ghostty")?;
        }
        Ok(())
    }

    fn git_head(&mut self, repository: &Path) -> Result<String, String> {
        let mut command = git_head_command(repository, environment_names());
        run_captured(&mut command, "leer el commit traído")
    }

    fn download_dependency(&mut self, url: &str, limit: u64) -> Result<Vec<u8>, String> {
        curl_download(url, limit, &DEPENDENCY_HOSTS)
    }

    fn zig_init(&mut self, zig: &Path, project: &Path, global_cache: &Path) -> Result<(), String> {
        let arguments = ["init".into(), "-m".into()];
        let mut command =
            zig_project_command(zig, project, &arguments, global_cache, environment_names());
        run_captured(&mut command, "crear un proyecto de Zig").map(drop)
    }

    fn zig_fetch(
        &mut self,
        zig: &Path,
        project: &Path,
        name: &str,
        archive: &Path,
        global_cache: &Path,
    ) -> Result<(), String> {
        let save = format!("--save={name}").into();
        let arguments = ["fetch".into(), save, archive.into()];
        let mut command =
            zig_project_command(zig, project, &arguments, global_cache, environment_names());
        run_captured(&mut command, "guardar una dependencia de Ghostty").map(drop)
    }

    fn zig_build(&mut self, build: &ZigBuild) -> Result<(), String> {
        let mut command = zig_build_command(build, environment_names());
        // La salida, a la vista: es el registro de la compilación en CI.
        let status = command
            .stdin(Stdio::null())
            .stdout(Stdio::inherit())
            .stderr(Stdio::inherit())
            .status()
            .map_err(|error| format!("no se pudo ejecutar `{}`: {error}", build.zig.display()))?;
        build_finished(status)
    }
}

/// Los nombres de las variables del entorno de este proceso: lo que las
/// órdenes de abajo reciben como `present` fuera de los tests.
fn environment_names() -> impl Iterator<Item = OsString> {
    std::env::vars_os().map(|(name, _)| name)
}

/// `Ok` si `zig build` acabó bien, y si no, el error.
fn build_finished(status: ExitStatus) -> Result<(), String> {
    if status.success() {
        Ok(())
    } else {
        Err(format!(
            "`zig build` falló ({status}). Su salida está justo encima"
        ))
    }
}

/// Quita del entorno de `command` cada variable de `present` cuyo nombre
/// empieza por `prefix`. `present` son los nombres del entorno de este
/// proceso; los tests le pasan otros.
fn clean_environment(
    command: &mut Command,
    present: impl IntoIterator<Item = OsString>,
    prefix: &str,
) {
    for name in present {
        if name.to_string_lossy().starts_with(prefix) {
            command.env_remove(name);
        }
    }
}

/// Lo que dice `tar` de las entradas de `archive`, que lleva `what`. Lo usa también
/// `first_screens.rs`.
pub fn tar_list(archive: &Path, what: &str) -> Result<TarListing, String> {
    let task = format!("listar {what}");
    let names = run_captured(&mut tar_command("-tf", archive), &task)?;
    let verbose = run_captured(&mut tar_command("-tvf", archive), &task)?;
    Ok(TarListing {
        names: names.lines().map(str::to_owned).collect(),
        verbose: verbose.lines().map(str::to_owned).collect(),
    })
}

/// Saca en `into` todo lo que lleva `archive`, que es `what`. Antes hay que haberlo mirado con
/// `build_ghostty::check_tar`.
pub fn tar_extract(archive: &Path, into: &Path, what: &str) -> Result<(), String> {
    let task = format!("sacar {what}");
    run_captured(&mut tar_extract_command(archive, into), &task).map(drop)
}

/// `tar <mode> <archive>`, con `LC_ALL=C` y sin opciones del entorno.
fn tar_command(mode: &str, archive: &Path) -> Command {
    let mut command = Command::new(TAR);
    command.arg(mode).arg(archive).env("LC_ALL", "C");
    for variable in TAR_OPTION_VARIABLES {
        command.env_remove(variable);
    }
    command
}

/// `tar -xf <archive> -C <into>`: saca el archivo en `into` y no en la
/// carpeta desde la que se lanza, que en CI es la raíz del repositorio.
fn tar_extract_command(archive: &Path, into: &Path) -> Command {
    let mut command = tar_command("-xf", archive);
    command.arg("-C").arg(into);
    command
}

/// `<zig> version`, sin las variables `ZIG_*` de `present`.
fn zig_version_command(zig: &Path, present: impl IntoIterator<Item = OsString>) -> Command {
    let mut command = Command::new(zig);
    command.arg("version");
    clean_environment(&mut command, present, "ZIG_");
    command
}

/// Una orden de Zig en la carpeta de un proyecto, con esa caché global.
fn zig_project_command(
    zig: &Path,
    project: &Path,
    arguments: &[OsString],
    global_cache: &Path,
    present: impl IntoIterator<Item = OsString>,
) -> Command {
    let mut command = Command::new(zig);
    command.args(arguments).current_dir(project);
    clean_environment(&mut command, present, "ZIG_");
    command.env("ZIG_GLOBAL_CACHE_DIR", global_cache);
    command
}

/// Las opciones de una orden de `git`: `GIT_CONFIG` y después `rest`.
fn git_arguments(rest: &[&str]) -> Vec<String> {
    GIT_CONFIG
        .iter()
        .chain(rest)
        .map(|argument| (*argument).to_owned())
        .collect()
}

/// Las órdenes con las que se trae `commit` de `url` a una carpeta nueva:
/// crearla sin plantillas, traer solo ese commit, sin etiquetas ni historia,
/// y sacarlo.
fn git_fetch_steps(url: &str, commit: &str) -> Vec<Vec<String>> {
    vec![
        git_arguments(&["init", "--quiet", "--template="]),
        git_arguments(&[
            "fetch",
            "--quiet",
            "--depth",
            "1",
            "--no-tags",
            "--no-recurse-submodules",
            url,
            commit,
        ]),
        git_arguments(&["checkout", "--quiet", "--detach", "FETCH_HEAD"]),
    ]
}

/// `git -C <folder> <arguments>`, sin las variables `GIT_*` de `present`, el
/// entorno de quien lo ejecuta, y con las de `GIT_ENVIRONMENT`. `git -C` con
/// una carpeta que no existe falla, salvo con `init`, que la crea: la
/// primera orden de `git_fetch_steps`.
fn git_command(
    folder: &Path,
    arguments: &[String],
    present: impl IntoIterator<Item = OsString>,
) -> Command {
    let mut command = Command::new(GIT);
    let init = arguments.iter().any(|argument| argument == "init");
    if init {
        command.args(arguments).arg(folder);
    } else {
        command.arg("-C").arg(folder).args(arguments);
    }
    clean_environment(&mut command, present, "GIT_");
    for (name, value) in GIT_ENVIRONMENT {
        command.env(name, value);
    }
    command
}

/// La orden que lee el commit de `HEAD` del repositorio de `repository`.
fn git_head_command(repository: &Path, present: impl IntoIterator<Item = OsString>) -> Command {
    git_command(repository, &git_arguments(&["rev-parse", "HEAD"]), present)
}

/// `zig build` con las opciones de `build` y `--prefix`, lanzado desde la
/// carpeta del código, sin las variables `ZIG_*` de `present`, el entorno de
/// quien lo ejecuta, y con las dos cachés.
fn zig_build_command(build: &ZigBuild, present: impl IntoIterator<Item = OsString>) -> Command {
    let mut command = Command::new(build.zig);
    command
        .arg("build")
        .args(build.arguments)
        .arg("--prefix")
        .arg(build.prefix)
        .current_dir(build.source);
    clean_environment(&mut command, present, "ZIG_");
    command
        .env("ZIG_GLOBAL_CACHE_DIR", build.global_cache)
        .env("ZIG_LOCAL_CACHE_DIR", build.local_cache);
    command
}

/// Lanza `command`, espera a que acabe y devuelve lo que escribió, que tiene
/// que ser UTF-8. Si acaba mal, el error dice qué se estaba haciendo
/// (`task`) y el principio de lo que escribió en su salida de errores.
pub fn run_captured(command: &mut Command, task: &str) -> Result<String, String> {
    let program = command.get_program().to_string_lossy().into_owned();
    let output = command
        .stdin(Stdio::null())
        .output()
        .map_err(|error| format!("no se pudo ejecutar `{program}` para {task}: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "`{program}` falló al {task} ({}): {}",
            output.status,
            excerpt(&String::from_utf8_lossy(&output.stderr))
        ));
    }
    String::from_utf8(output.stdout)
        .map_err(|_| format!("`{program}` escribió algo que no es UTF-8 al {task}"))
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;
    use std::path::PathBuf;

    use super::*;

    /// Las variables de `command`: las que pone y, con `None`, las que quita.
    fn environment(command: &Command) -> Vec<(String, Option<String>)> {
        command
            .get_envs()
            .map(|(name, value)| {
                (
                    name.to_string_lossy().into_owned(),
                    value.map(|value| value.to_string_lossy().into_owned()),
                )
            })
            .collect()
    }

    fn arguments(command: &Command) -> Vec<String> {
        command
            .get_args()
            .map(|argument| argument.to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn la_descarga_solo_pide_zig_a_ziglang_org_y_no_lanza_nada_si_no() {
        let mut tools = SystemBuildTools;
        for url in [
            "https://api.nuget.org/v3-flatcontainer/a.nupkg",
            "https://release.files.ghostty.org/1.0.2/a.zip",
            "https://github.com/ziglang/zig/releases/a.tar.xz",
            "http://ziglang.org/download/0.17.0/a.tar.xz",
        ] {
            let error = tools.download(url, 10).unwrap_err();
            // El error de `allowed_url_in`: `curl` no llegó a lanzarse.
            assert!(error.starts_with("no se pide `"), "{url}: {error}");
        }
    }

    #[test]
    fn una_dependencia_solo_se_pide_a_su_host() {
        for url in [
            "https://ziglang.org/download/0.17.0/a.tar.xz",
            "https://github.com/a/a.tar.gz",
            "http://deps.files.ghostty.org/a.tar.gz",
        ] {
            let error = SystemBuildTools.download_dependency(url, 10).unwrap_err();
            assert!(error.starts_with("no se pide `"), "{url}: {error}");
        }
    }

    #[test]
    fn zig_se_lanza_en_su_proyecto_con_la_cache_global() {
        let [zig, project, cache] = ["zig/zig", "proyecto", "caché"].map(Path::new);
        let asked = ["fetch", "--save=d0", "a.tar.gz"].map(OsString::from);
        let command = zig_project_command(zig, project, &asked, cache, present());

        assert_eq!(command.get_program(), OsStr::new("zig/zig"));
        assert_eq!(arguments(&command), ["fetch", "--save=d0", "a.tar.gz"]);
        assert_eq!(command.get_current_dir(), Some(project));
        let mut found = environment(&command);
        found.sort();
        assert_eq!(
            found,
            owned(&[
                ("ZIG_GLOBAL_CACHE_DIR", Some("caché")),
                ("ZIG_LIB_DIR", None),
                ("ZIG_LOCAL_CACHE_DIR", None),
                ("ZIG_VERBOSE_LINK", None),
            ])
        );
    }

    #[test]
    fn git_no_se_lanza_para_un_repositorio_de_otro_host() {
        let mut tools = SystemBuildTools;
        let into = PathBuf::from("no-existe");
        for url in [
            "https://ziglang.org/ghostty.git",
            "http://github.com/ghostty-org/ghostty.git",
            "git@github.com:ghostty-org/ghostty.git",
            "ssh://github.com/ghostty-org/ghostty.git",
        ] {
            let error = tools
                .git_fetch(url, "0123456789abcdef0123456789abcdef01234567", &into)
                .unwrap_err();
            assert!(error.starts_with("no se pide `"), "{url}: {error}");
        }
        assert!(!into.exists());
    }

    #[test]
    fn git_trae_un_solo_commit_por_https_sin_ganchos_ni_redirecciones() {
        let url = "https://github.com/ghostty-org/ghostty.git";
        let commit = "0123456789abcdef0123456789abcdef01234567";
        let steps = git_fetch_steps(url, commit);

        // Cada orden lleva delante la misma configuración.
        for step in &steps {
            assert_eq!(step[..GIT_CONFIG.len()], GIT_CONFIG.map(str::to_owned));
        }
        let rest: Vec<Vec<&str>> = steps
            .iter()
            .map(|step| {
                step[GIT_CONFIG.len()..]
                    .iter()
                    .map(String::as_str)
                    .collect()
            })
            .collect();
        assert_eq!(
            rest,
            [
                vec!["init", "--quiet", "--template="],
                vec![
                    "fetch",
                    "--quiet",
                    "--depth",
                    "1",
                    "--no-tags",
                    "--no-recurse-submodules",
                    url,
                    commit,
                ],
                vec!["checkout", "--quiet", "--detach", "FETCH_HEAD"],
            ]
        );
        for setting in [
            "core.hooksPath=/dev/null",
            "protocol.allow=never",
            "protocol.https.allow=always",
            "http.followRedirects=false",
        ] {
            assert!(GIT_CONFIG.contains(&setting), "{setting}");
        }
    }

    /// Unas variables de quien ejecuta el comando: las `GIT_*` y las `ZIG_*`
    /// que cambiarían lo que hacen `git` y Zig, y otras que no se tocan.
    fn present() -> Vec<OsString> {
        [
            "GIT_DIR",
            "GIT_WORK_TREE",
            "GIT_CONFIG_COUNT",
            "GIT_CONFIG_KEY_0",
            "GIT_CONFIG_VALUE_0",
            "GIT_CONFIG_GLOBAL",
            "GIT_EXEC_PATH",
            "ZIG_LIB_DIR",
            "ZIG_GLOBAL_CACHE_DIR",
            "ZIG_LOCAL_CACHE_DIR",
            "ZIG_VERBOSE_LINK",
            "PATH",
            "HOME",
            "GITHUB_TOKEN",
        ]
        .map(OsString::from)
        .to_vec()
    }

    fn owned(pairs: &[(&str, Option<&str>)]) -> Vec<(String, Option<String>)> {
        pairs
            .iter()
            .map(|(name, value)| ((*name).to_owned(), value.map(str::to_owned)))
            .collect()
    }

    /// El entorno que tiene que llevar toda orden de `git` con `present`:
    /// sin las `GIT_*` de quien lo ejecuta y con las tres que se le ponen.
    fn git_environment() -> Vec<(String, Option<String>)> {
        owned(&[
            ("GIT_CONFIG_COUNT", None),
            ("GIT_CONFIG_GLOBAL", Some("/dev/null")),
            ("GIT_CONFIG_KEY_0", None),
            ("GIT_CONFIG_NOSYSTEM", Some("1")),
            ("GIT_CONFIG_VALUE_0", None),
            ("GIT_DIR", None),
            ("GIT_EXEC_PATH", None),
            ("GIT_TERMINAL_PROMPT", Some("0")),
            ("GIT_WORK_TREE", None),
        ])
    }

    #[test]
    fn git_se_lanza_en_su_carpeta_y_con_el_entorno_limpio() {
        let folder = Path::new("fuente");
        let steps = git_fetch_steps("https://github.com/a.git", "0");

        // `init` crea la carpeta: va al final.
        let init = git_command(folder, &steps[0], present());
        assert_eq!(init.get_program(), OsStr::new("git"));
        let found = arguments(&init);
        assert_eq!(found[GIT_CONFIG.len()], "init");
        assert_eq!(found.last().map(String::as_str), Some("fuente"));
        assert!(!found.contains(&"-C".to_owned()), "{found:?}");
        assert!(found.contains(&"--template=".to_owned()), "{found:?}");
        assert!(
            found.contains(&"protocol.allow=never".to_owned()),
            "{found:?}"
        );

        // Las demás, con `-C` delante.
        let mut commands = vec![init];
        for step in &steps[1..] {
            let command = git_command(folder, step, present());
            let found = arguments(&command);
            assert_eq!(found[..2], ["-C".to_owned(), "fuente".to_owned()]);
            assert_eq!(found[2..], step[..]);
            commands.push(command);
        }

        // Cada una, sin las variables `GIT_*` de quien lo ejecuta, con las
        // tres que se le ponen y sin tocar las demás.
        for command in &commands {
            let mut found = environment(command);
            found.sort();
            assert_eq!(found, git_environment(), "{:?}", arguments(command));
        }
    }

    #[test]
    fn el_commit_traido_se_lee_de_head() {
        let command = git_head_command(Path::new("fuente"), present());

        assert_eq!(command.get_program(), OsStr::new("git"));
        let mut expected = vec!["-C".to_owned(), "fuente".to_owned()];
        expected.extend(GIT_CONFIG.map(str::to_owned));
        expected.extend(["rev-parse".to_owned(), "HEAD".to_owned()]);
        assert_eq!(arguments(&command), expected);
        let mut found = environment(&command);
        found.sort();
        assert_eq!(found, git_environment());
    }

    #[test]
    fn el_entorno_se_limpia_por_prefijo() {
        let mut command = Command::new("git");
        let present = [
            "GIT_DIR",
            "GIT_WORK_TREE",
            "GIT_CONFIG_PARAMETERS",
            "PATH",
            "HOME",
            "GITHUB_TOKEN",
        ]
        .map(OsString::from);

        clean_environment(&mut command, present, "GIT_");

        let mut removed: Vec<(String, Option<String>)> = environment(&command);
        removed.sort();
        assert_eq!(
            removed,
            [
                ("GIT_CONFIG_PARAMETERS".to_owned(), None),
                ("GIT_DIR".to_owned(), None),
                ("GIT_WORK_TREE".to_owned(), None),
            ]
        );
    }

    #[test]
    fn tar_corre_en_ingles_y_sin_opciones_del_entorno() {
        let archive = Path::new("zig.tar.xz");
        let into = Path::new("zig");
        let commands = [
            (tar_command("-tf", archive), vec!["-tf", "zig.tar.xz"]),
            (tar_command("-tvf", archive), vec!["-tvf", "zig.tar.xz"]),
            // Saca en la carpeta que se le da, no en la actual.
            (
                tar_extract_command(archive, into),
                vec!["-xf", "zig.tar.xz", "-C", "zig"],
            ),
        ];
        for (command, expected) in commands {
            assert_eq!(command.get_program(), OsStr::new("tar"));
            assert_eq!(arguments(&command), expected);
            let mut found = environment(&command);
            found.sort();
            assert_eq!(
                found,
                owned(&[
                    ("LC_ALL", Some("C")),
                    ("TAR_OPTIONS", None),
                    ("TAR_READER_OPTIONS", None),
                ]),
                "{expected:?}"
            );
        }
    }

    #[test]
    fn zig_version_corre_sin_las_variables_de_zig() {
        let command = zig_version_command(Path::new("zig/zig"), present());

        assert_eq!(command.get_program(), OsStr::new("zig/zig"));
        assert_eq!(arguments(&command), ["version"]);
        let mut found = environment(&command);
        found.sort();
        assert_eq!(
            found,
            owned(&[
                ("ZIG_GLOBAL_CACHE_DIR", None),
                ("ZIG_LIB_DIR", None),
                ("ZIG_LOCAL_CACHE_DIR", None),
                ("ZIG_VERBOSE_LINK", None),
            ])
        );
    }

    /// Un estado de salida con el código `code`, como el de un proceso que
    /// acaba con `exit(code)`.
    #[cfg(windows)]
    fn exit_status(code: u8) -> ExitStatus {
        std::os::windows::process::ExitStatusExt::from_raw(u32::from(code))
    }

    /// Lo mismo en Unix, donde el código va en el segundo byte del estado.
    #[cfg(unix)]
    fn exit_status(code: u8) -> ExitStatus {
        std::os::unix::process::ExitStatusExt::from_raw(i32::from(code) << 8)
    }

    #[test]
    fn un_zig_build_que_acaba_mal_es_un_error() {
        assert_eq!(build_finished(exit_status(0)), Ok(()));
        for code in [1, 2, 255] {
            let error = build_finished(exit_status(code)).unwrap_err();
            assert!(error.starts_with("`zig build` falló ("), "{code}: {error}");
        }
    }

    #[test]
    fn zig_build_se_lanza_desde_el_codigo_con_el_prefijo_y_las_dos_caches() {
        let arguments_in = vec!["-Demit-lib-vt=true".to_owned(), "-Dtarget=x".to_owned()];
        let build = ZigBuild {
            zig: Path::new("zig/zig"),
            source: Path::new("fuente"),
            arguments: &arguments_in,
            prefix: Path::new("instalado"),
            global_cache: Path::new("cache-global"),
            local_cache: Path::new("cache-local"),
        };

        let command = zig_build_command(&build, present());

        assert_eq!(command.get_program(), OsStr::new("zig/zig"));
        assert_eq!(
            arguments(&command),
            [
                "build",
                "-Demit-lib-vt=true",
                "-Dtarget=x",
                "--prefix",
                "instalado"
            ]
        );
        assert_eq!(command.get_current_dir(), Some(Path::new("fuente")));
        // Sin las `ZIG_*` de quien lo ejecuta, salvo las dos cachés, que son
        // las suyas.
        let mut found = environment(&command);
        found.sort();
        assert_eq!(
            found,
            owned(&[
                ("ZIG_GLOBAL_CACHE_DIR", Some("cache-global")),
                ("ZIG_LIB_DIR", None),
                ("ZIG_LOCAL_CACHE_DIR", Some("cache-local")),
                ("ZIG_VERBOSE_LINK", None),
            ])
        );
    }
}
