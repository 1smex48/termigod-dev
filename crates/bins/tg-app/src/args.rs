//! Lo que se escribe detrás de `termigod`.

use std::ffi::OsString;
use std::path::PathBuf;

pub(crate) const HELP: &str = "\
Termigod: un terminal para trabajar con agentes.

Uso: termigod [opciones]

Opciones:
  --perf-log ARCHIVO   Apunta en ARCHIVO cuándo se pinta la ventana, para medir.
                       No lleva nada de lo que se ve en ella ni de lo que se escribe.
  --settings ARCHIVO   Usa ese archivo de configuración y no el del usuario.
  --data CARPETA       Guarda ahí las disposiciones, las grabaciones, las sesiones de
                       agentes con sus carpetas de trabajo y el registro de fallos, y no
                       en la carpeta del usuario.
  --version            Dice la versión.
  --help               Enseña esta ayuda.
";

/// Lo que pone Velopack, el instalador, como primer argumento cuando lanza el programa para
/// avisarle: recién instalado, recién actualizado, a punto de cambiar de versión y a punto de
/// desinstalarse. Detrás va la versión. Espera un 0, y pronto (`run_hook`, en `src/bins` de
/// Velopack 1.2.161).
const INSTALLER_HOOKS: [&str; 4] = [
    "--veloapp-install",
    "--veloapp-updated",
    "--veloapp-obsolete",
    "--veloapp-uninstall",
];

/// Qué hay que hacer.
#[derive(Debug, PartialEq)]
pub(crate) enum Order {
    /// Es un aviso del instalador, y no hay nada que preparar ni que quitar.
    Nothing,
    Help,
    Version,
    Run(Options),
}

/// Con qué se abre la app. Lo que falta sale de las carpetas del usuario.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Options {
    pub(crate) perf_log: Option<PathBuf>,
    pub(crate) settings: Option<PathBuf>,
    pub(crate) data: Option<PathBuf>,
}

/// Lee los argumentos, sin el nombre del programa. El error es para quien los ha escrito.
///
/// `--help` y `--version` ganan a todo lo que haya detrás, y un aviso del instalador, a todo.
pub(crate) fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Order, String> {
    let mut args = args.into_iter().peekable();
    if args
        .peek()
        .is_some_and(|first| INSTALLER_HOOKS.iter().any(|hook| first == hook))
    {
        return Ok(Order::Nothing);
    }
    let mut options = Options::default();
    while let Some(arg) = args.next() {
        let place = match arg.to_str() {
            Some("--help" | "-h") => return Ok(Order::Help),
            Some("--version" | "-V") => return Ok(Order::Version),
            Some("--perf-log") => &mut options.perf_log,
            Some("--settings") => &mut options.settings,
            Some("--data") => &mut options.data,
            _ => return Err(format!("no conozco «{}»", arg.display())),
        };
        let name = arg.display();
        // Una ruta que de verdad empiece así se puede escribir con `./` delante.
        let value = args
            .next()
            .filter(|value| !value.is_empty() && !value.as_encoded_bytes().starts_with(b"--"))
            .ok_or_else(|| format!("a {name} le falta la ruta"))?;
        if place.replace(value.into()).is_some() {
            return Err(format!("{name} está dos veces"));
        }
    }
    Ok(Order::Run(options))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(args: &[&str]) -> Result<Order, String> {
        parse(args.iter().map(OsString::from))
    }

    #[test]
    fn sin_nada_se_abre_con_lo_del_usuario() {
        assert_eq!(parsed(&[]), Ok(Order::Run(Options::default())));
    }

    #[test]
    fn cada_ruta_va_a_su_sitio() {
        let args = ["--data", "d", "--perf-log", "p", "--settings", "s"];
        let options = Options {
            perf_log: Some("p".into()),
            settings: Some("s".into()),
            data: Some("d".into()),
        };
        assert_eq!(parsed(&args), Ok(Order::Run(options)));
    }

    #[test]
    fn la_ayuda_y_la_version_ganan_a_lo_que_haya_detras() {
        for arg in ["--help", "-h"] {
            assert_eq!(parsed(&["--data", "d", arg, "--raro"]), Ok(Order::Help));
        }
        for arg in ["--version", "-V"] {
            assert_eq!(parsed(&[arg, "--raro"]), Ok(Order::Version));
        }
    }

    #[test]
    fn el_instalador_no_pide_nada_lleve_lo_que_lleve_detras() {
        for hook in INSTALLER_HOOKS {
            for rest in [
                &[][..],
                &["0.1.0-dev.1"],
                &["--raro", "--data"],
                &["--help"],
            ] {
                let args = [&[hook], rest].concat();
                assert_eq!(parsed(&args), Ok(Order::Nothing), "{args:?}");
            }
            // Velopack lo pone siempre el primero. Detrás de otra cosa no es suyo.
            let error = Err(format!("no conozco «{hook}»"));
            assert_eq!(parsed(&["--data", "d", hook]), error);
        }
        assert!(parsed(&["--veloapp-otra"]).is_err());
    }

    #[test]
    fn lo_que_no_vale_se_dice() {
        for (args, message) in [
            (&["--raro"][..], "no conozco «--raro»"),
            (&["carpeta"], "no conozco «carpeta»"),
            (&[""], "no conozco «»"),
            (&["--perf-log"], "a --perf-log le falta la ruta"),
            (&["--data", ""], "a --data le falta la ruta"),
            (&["--data", "--settings", "s"], "a --data le falta la ruta"),
            (&["--data", "a", "--data", "b"], "--data está dos veces"),
        ] {
            assert_eq!(parsed(args), Err(message.to_owned()), "{args:?}");
        }
        assert!(parsed(&["--data", "./--rara"]).is_ok());
    }

    #[test]
    fn la_ayuda_nombra_todas_las_opciones() {
        for option in ["--perf-log", "--settings", "--data", "--version", "--help"] {
            assert!(HELP.contains(&format!("\n  {option} ")), "{option}");
        }
        assert!(HELP.lines().all(|line| line.chars().count() <= 90));
        // Lo del instalador no lo escribe nadie a mano.
        assert!(!HELP.contains("velo"));
    }
}
