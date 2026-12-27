//! Compilar un binario del workspace y saber dónde quedó, para los comandos
//! que ejecutan uno: `vt-suite`, `agent-smoke` y `bench`.
//!
//! Se compila con cargo y se ejecuta después, sin `cargo run`, como hace CI
//! con `xtask`: un `runner` de la configuración de cargo podría ejecutar otro
//! programa en su lugar. Dónde quedó lo dice cargo, porque lo cambian
//! `CARGO_TARGET_DIR` y la configuración.

use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::thread;

use serde::Deserialize;

/// Con esto, la lista de lo que salió va en JSON a la salida normal; lo que
/// diga el compilador, a la de errores, como siempre.
const MESSAGE_FORMAT: [&str; 2] = ["--message-format", "json-render-diagnostics"];

/// Compila con `cargo <args>` en `root` y devuelve dónde quedó el binario.
/// `args` pide uno solo. `cargo` es el programa, sin argumentos. Lo que digan
/// cargo y el compilador sale tal cual por la salida de errores.
pub fn build(cargo: Command, root: &Path, args: &[&str]) -> Result<PathBuf, String> {
    build_by(cargo, root, args, |mut cargo| {
        cargo.stderr(Stdio::inherit()).output()
    })
}

/// Lo mismo, pero lo que digan va a `err` con `~` donde ponga la carpeta
/// `home`: cargo escribe la ruta entera de cada crate que compila, y el mensaje
/// de que falta una biblioteca nativa, la de donde se buscó. Sale según llega,
/// sin colores ni barra de progreso.
pub fn build_without_home(
    cargo: Command,
    root: &Path,
    args: &[&str],
    home: &Path,
    err: &mut dyn Write,
) -> Result<PathBuf, String> {
    let home = home.to_string_lossy();
    build_by(cargo, root, args, |cargo| output_hiding(cargo, &home, err))
}

fn build_by(
    mut cargo: Command,
    root: &Path,
    args: &[&str],
    output: impl FnOnce(Command) -> io::Result<Output>,
) -> Result<PathBuf, String> {
    let args = [args, &MESSAGE_FORMAT].concat();
    let line = format!("cargo {}", args.join(" "));
    cargo.args(args).current_dir(root);
    let output = output(cargo).map_err(|error| format!("no se pudo ejecutar `{line}`: {error}"))?;
    if !output.status.success() {
        return Err(format!("`{line}` falló ({})", output.status));
    }
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .find_map(executable)
        .ok_or_else(|| format!("`{line}` no dice dónde dejó el binario"))
}

/// Ejecuta `command` y copia en `err` lo que diga por la salida de errores, con
/// `home` tapada. Lo de la salida normal, en lo que devuelve.
fn output_hiding(mut command: Command, home: &str, err: &mut dyn Write) -> io::Result<Output> {
    let (said, pipe) = io::pipe()?;
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(pipe);
    let child = command.spawn()?;
    // La tubería acaba cuando no la tiene abierta nadie, y `command` guarda una
    // copia.
    drop(command);
    // En otro hilo: si se llenara una de las dos salidas sin que nadie la lea,
    // cargo se quedaría esperando.
    let output = thread::spawn(move || child.wait_with_output());
    for line in BufReader::new(said).split(b'\n') {
        writeln!(err, "{}", hide(&String::from_utf8_lossy(&line?), home))?;
    }
    let lost = |_| io::Error::other("no se pudo leer lo que dijo");
    output.join().map_err(lost)?
}

/// `text` con `~` donde ponga la carpeta `home`, da igual con qué mayúsculas,
/// con qué barras y con cuántas seguidas: una ruta escrita con `{:?}` las lleva
/// dobles, y así escribe rustc la orden del enlazador cuando falla.
fn hide(text: &str, home: &str) -> String {
    let home = home.trim_end_matches(is_slash);
    if home.is_empty() {
        return text.to_owned();
    }
    let mut shown = String::new();
    let mut rest = text;
    while let Some(first) = rest.chars().next() {
        if let Some(after) = strip_path(rest, home) {
            shown.push('~');
            rest = after;
        } else {
            shown.push(first);
            rest = &rest[first.len_utf8()..];
        }
    }
    shown
}

fn is_slash(c: char) -> bool {
    c == '/' || c == '\\'
}

/// Lo que sigue a la ruta `path` en `text`, si empieza por ella.
fn strip_path<'a>(text: &'a str, path: &str) -> Option<&'a str> {
    let mut rest = text;
    let mut path = path.chars().peekable();
    while let Some(expected) = path.next() {
        let found = rest.chars().next()?;
        rest = &rest[found.len_utf8()..];
        if is_slash(expected) && is_slash(found) {
            // Las de `path` también pueden ser varias: una carpeta de red
            // empieza por dos.
            while path.next_if(|c| is_slash(*c)).is_some() {}
            rest = rest.trim_start_matches(is_slash);
        } else if !found.to_lowercase().eq(expected.to_lowercase()) {
            return None;
        }
    }
    Some(rest)
}

/// Lo que se usa de cada línea de JSON que escribe cargo. La ruta de un programa
/// solo la lleva la del que se pide, y aquí es uno.
#[derive(Deserialize)]
struct Message {
    executable: Option<PathBuf>,
}

/// Dónde está el binario, si `line` es la línea que lo dice.
fn executable(line: &str) -> Option<PathBuf> {
    serde_json::from_str::<Message>(line).ok()?.executable
}

#[cfg(test)]
mod tests {
    use std::env;
    use std::time::{Duration, Instant};

    use super::*;
    use crate::testing::{TempFolder, TempWorkspace, cargo};

    #[test]
    fn la_carpeta_del_usuario_se_tapa_se_escriba_como_se_escriba() {
        let windows = r"C:\Users\Zoé";
        let network = r"\\casas\Zoé";
        for (text, home, expected) in [
            (
                r"(C:\Users\Zoé\repo) y c:/users/ZOÉ/repo",
                windows,
                r"(~\repo) y ~/repo",
            ),
            (r"C:\Users\Zoé", r"C:\Users\Zoé\", "~"),
            // Con `{:?}`, y con `{:?}` de algo que ya lo llevaba.
            (
                r#""/OUT:C:\\Users\\Zoé\\x" "C:\\\\Users\\\\Zoé\\\\x""#,
                windows,
                r#""/OUT:~\\x" "~\\\\x""#,
            ),
            (
                r#"\\casas\Zoé\x "\\\\casas\\Zoé\\x""#,
                network,
                r#"~\x "~\\x""#,
            ),
            (r"D:\Users\Zoé ñ", windows, r"D:\Users\Zoé ñ"),
            ("en /home/yo/repo", "/home/yo", "en ~/repo"),
            ("en /home/yo/repo", "", "en /home/yo/repo"),
            ("en /home/yo/repo", "/", "en /home/yo/repo"),
        ] {
            assert_eq!(hide(text, home), expected);
        }
    }

    /// Un proyecto con un programa, `app`, que no se compila por lo que hace su
    /// `build.rs`.
    fn broken(label: &str, build: &str) -> TempWorkspace {
        let project = TempWorkspace::new(
            label,
            "[workspace]\nresolver = \"3\"\nmembers = [\"app\"]\n",
        );
        project.krate("app", "app", "");
        project.write("app/src/main.rs", "fn main() {}");
        project.write("app/build.rs", &format!("fn main() {{\n    {build}\n}}\n"));
        project
    }

    /// Lo que se dice al compilar `app` si la carpeta del usuario es `home`.
    fn said(project: &TempWorkspace, home: &Path) -> String {
        let mut command = Command::new(cargo());
        command.env("CARGO_TARGET_DIR", project.root().join("compilado"));
        let mut said = Vec::new();
        let args = ["build", "--bin", "app"];
        let result = build_without_home(command, project.root(), &args, home, &mut said);
        assert!(result.unwrap_err().contains("` falló ("));
        String::from_utf8(said).unwrap()
    }

    fn name(project: &TempWorkspace) -> &str {
        project.root().file_name().unwrap().to_str().unwrap()
    }

    /// Como falla `tg-vt-ghostty` si no está su biblioteca: su `build.rs` dice
    /// dónde la buscó, con la ruta entera.
    #[test]
    fn si_falta_una_biblioteca_se_dice_sin_la_carpeta_del_usuario() {
        let project = broken(
            "program-sin-carpeta",
            "println!(\"cargo::error=se buscó {}/lib\", env!(\"CARGO_MANIFEST_DIR\"));",
        );
        let name = name(&project);

        // En macOS queda `/private~`: la carpeta temporal es un enlace, y cargo
        // la sigue.
        let shown = said(&project, project.root()).replace('\\', "/");
        assert!(shown.contains("~/app/lib"), "{shown}");
        assert!(shown.contains("~/app)"), "{shown}");
        // Con otra carpeta sale entera: es esta la que se ha tapado.
        assert!(!shown.contains(name), "{shown}");
        assert!(said(&project, Path::new("/no-existe")).contains(name));
    }

    /// Como falla si la biblioteca está, pero dañada: rustc escribe la orden
    /// entera del enlazador, y en Windows con las barras de las rutas dobles.
    #[test]
    fn si_no_se_enlaza_se_dice_sin_la_carpeta_del_usuario() {
        let project = broken(
            "program-sin-enlazar",
            "println!(\"cargo::rustc-link-arg=falta.o\");",
        );
        let name = name(&project);

        let shown = said(&project, project.root());
        assert!(shown.contains("falta.o"), "{shown}");
        assert!(!shown.contains(name), "{shown}");
        let slash = if cfg!(windows) { r"\\" } else { "/" };
        let shown = said(&project, Path::new("/no-existe"));
        assert!(shown.contains(&format!("{name}{slash}")), "{shown}");
    }

    /// Apunta en `said` lo que le llega y, en cuanto lleva la primera línea,
    /// crea el archivo `seen`.
    struct Screen<'a> {
        said: Vec<u8>,
        seen: &'a Path,
    }

    impl Write for Screen<'_> {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.said.extend(bytes);
            if String::from_utf8_lossy(&self.said).contains("PRIMERA\n") {
                std::fs::write(self.seen, "")?;
            }
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    /// Una compilación desde cero dura minutos, y sin decir nada parecería
    /// colgada. El programa es este mismo test: dice una línea y no dice la otra
    /// hasta que alguien ha visto la primera.
    #[test]
    fn lo_que_dice_sale_segun_llega() {
        const AGAIN: &str = "TERMIGOD_XTASK_PROGRAM";
        if let Some(seen) = env::var_os(AGAIN) {
            eprintln!("PRIMERA");
            let limit = Instant::now() + Duration::from_secs(20);
            while !Path::new(&seen).exists() {
                assert!(Instant::now() < limit, "nadie ha visto la primera");
                thread::sleep(Duration::from_millis(5));
            }
            eprintln!("SEGUNDA");
            return;
        }
        let folder = TempFolder::new("program-segun-llega");
        let seen = folder.path().join("vista");
        let mut command = Command::new(env::current_exe().unwrap());
        let name = "program::tests::lo_que_dice_sale_segun_llega";
        command
            .args(["--exact", name, "--nocapture"])
            .env(AGAIN, &seen);
        let mut screen = Screen {
            said: Vec::new(),
            seen: &seen,
        };
        let output = output_hiding(command, "", &mut screen).unwrap();
        let said = String::from_utf8(screen.said).unwrap();
        assert!(output.status.success(), "{said}");
        assert!(said.contains("SEGUNDA\n"), "{said}");
    }
}
