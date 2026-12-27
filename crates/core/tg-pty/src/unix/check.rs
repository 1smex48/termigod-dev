//! Lo que se mira de un `SpawnSpec` o de un `ProgramSpec` antes de abrir nada, y lo que
//! el programa recién nacido le cuenta a este proceso si no llega a arrancar.

use std::ffi::{OsStr, OsString};
use std::path::Path;

use super::SPAWN;
use crate::{CommandSpec, Error, Result};

/// El programa y sus argumentos, si se puede lanzar en `cwd` y con `env`.
pub(super) fn check<'a>(
    command: &'a CommandSpec,
    cwd: &Path,
    env: &[(OsString, OsString)],
) -> Result<(&'a Path, &'a [OsString])> {
    let CommandSpec::Args { program, args } = command else {
        return refuse(
            "una línea ya montada solo se puede lanzar en Windows: aquí van el programa y sus \
             argumentos por separado",
        );
    };
    for (path, what) in [(&**program, "del programa"), (cwd, "de la carpeta")] {
        // Sin ella, el sistema buscaría el programa en el `PATH`.
        if !path.as_os_str().as_encoded_bytes().starts_with(b"/") {
            let path = path.display();
            return refuse(format!("hace falta la ruta completa {what}, no «{path}»"));
        }
        whole(&format!("la ruta {what}"), path.as_os_str())?;
    }
    for arg in args {
        whole("un argumento", arg)?;
    }
    for (name, value) in env {
        whole("el nombre de una variable de entorno", name)?;
        let bytes = name.as_encoded_bytes();
        // Uno que empieza por `=` vale, como para la biblioteca estándar: este
        // proceso puede tener alguna así, y entonces no se podría lanzar nada.
        if bytes.is_empty() || bytes[1..].contains(&b'=') {
            let name = name.display();
            return refuse(format!("«{name}» no puede ser una variable de entorno"));
        }
        // Sin el valor, que puede ser una clave.
        whole(&format!("la variable «{}»", name.display()), value)?;
    }
    Ok((program, args))
}

/// El sistema cortaría el texto en el carácter nulo.
fn whole(what: &str, text: &OsStr) -> Result<()> {
    if text.as_encoded_bytes().contains(&0) {
        return refuse(format!("{what} lleva dentro un carácter nulo"));
    }
    Ok(())
}

fn refuse<T>(detail: impl Into<String>) -> Result<T> {
    Err(Error::new(SPAWN, detail))
}

/// Un paso del proceso nuevo antes de convertirse en el programa, de los que
/// pueden fallar.
///
/// Lo único que la biblioteca estándar trae de vuelta de ese proceso es un
/// número de error. Con [`code`](Self::code) lleva también qué paso era; sin él,
/// no poder ejecutar el programa y no poder darle el terminal serían lo mismo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Step {
    DieWithUs = 1,
    Session = 2,
    Terminal = 3,
}

/// Mayor que cualquier número de error del sistema.
const STEP: i32 = 1 << 16;

impl Step {
    pub(super) fn code(self, errno: i32) -> i32 {
        self as i32 * STEP + errno
    }

    /// El paso y el número de error del sistema. Sin paso, lo que falló es usar
    /// la carpeta o ejecutar el programa.
    pub(super) fn split(code: i32) -> (Option<Self>, i32) {
        let step = [Self::DieWithUs, Self::Session, Self::Terminal]
            .into_iter()
            .find(|step| *step as i32 == code / STEP);
        (step, code % STEP)
    }

    /// Lo que no se pudo hacer.
    pub(super) fn what(self) -> &'static str {
        match self {
            Self::DieWithUs => "atar el programa a este proceso",
            Self::Session => "darle al programa su propia sesión",
            Self::Terminal => "darle al programa el pseudoterminal",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ClosePolicy, GlyphWidth, GridSize, SpawnSpec};

    fn spec() -> SpawnSpec {
        SpawnSpec {
            command: CommandSpec::Args {
                program: "/bin/un programa".into(),
                args: vec!["".into(), "con espacio".into()],
            },
            cwd: "/".into(),
            env: vec![
                ("VACIA".into(), "".into()),
                ("ñ".into(), "a=b".into()),
                ("=A".into(), "".into()),
            ],
            size: GridSize::new(80, 24).unwrap(),
            glyph_width: GlyphWidth::Grapheme,
            on_close: ClosePolicy::KillTree,
        }
    }

    fn check(spec: &SpawnSpec) -> Result<(&Path, &[OsString])> {
        super::check(&spec.command, &spec.cwd, &spec.env)
    }

    #[test]
    fn lo_que_se_puede_lanzar_pasa_tal_como_esta() {
        let spec = spec();
        let (program, args) = check(&spec).unwrap();
        assert_eq!(program, Path::new("/bin/un programa"));
        assert_eq!(args, ["", "con espacio"]);
    }

    #[test]
    fn lo_que_no_se_puede_lanzar_dice_por_que() {
        fn args(program: &str, arg: &str) -> CommandSpec {
            CommandSpec::Args {
                program: program.into(),
                args: vec!["bien".into(), arg.into()],
            }
        }
        type Change = fn(&mut SpawnSpec);
        let line: Change = |spec| {
            spec.command = CommandSpec::Line {
                program: "/bin/sh".into(),
                line: "sh -c ls".into(),
            }
        };
        let cases: [(Change, &str); 13] = [
            (line, "solo se puede lanzar en Windows"),
            (
                |spec| spec.command = args("sh", ""),
                "del programa, no «sh»",
            ),
            (
                |spec| spec.command = args("./a", ""),
                "del programa, no «./a»",
            ),
            (|spec| spec.command = args("", ""), "del programa, no «»"),
            (|spec| spec.cwd = "a/b".into(), "de la carpeta, no «a/b»"),
            (
                |spec| spec.command = args("/a\0b", ""),
                "la ruta del programa",
            ),
            (|spec| spec.cwd = "/a\0b".into(), "la ruta de la carpeta"),
            (
                |spec| spec.command = args("/a", "x\0"),
                "un argumento lleva",
            ),
            (|spec| spec.env[0].0 = "".into(), "«» no puede ser una var"),
            (|spec| spec.env[1].0 = "A=B".into(), "«A=B» no puede ser"),
            (|spec| spec.env[1].0 = "=A=".into(), "«=A=» no puede ser"),
            (|spec| spec.env[1].0 = "==".into(), "«==» no puede ser"),
            (|spec| spec.env[1].0 = "A\0B".into(), "el nombre de una var"),
        ];
        for (change, expected) in cases {
            let mut spec = spec();
            change(&mut spec);
            let error = check(&spec).unwrap_err();
            assert!(error.detail().contains(expected), "{expected}: {error}");
            assert_eq!(error.operation(), "lanzar el programa");
        }
        // Un valor puede ser una clave: el error no lo enseña.
        let mut spec = spec();
        spec.env.push(("CLAVE".into(), "secreto\0".into()));
        let error = check(&spec).unwrap_err();
        assert!(error.detail().contains("la variable «CLAVE»"), "{error}");
        assert!(!error.detail().contains("secreto"), "{error}");
    }

    #[test]
    fn el_numero_de_error_lleva_el_paso() {
        for (step, what) in [
            (Step::DieWithUs, "a este proceso"),
            (Step::Session, "su propia sesión"),
            (Step::Terminal, "el pseudoterminal"),
        ] {
            assert_eq!(Step::split(step.code(25)), (Some(step), 25));
            assert!(step.what().ends_with(what), "{step:?}");
        }
        // Uno del sistema tal cual.
        assert_eq!(Step::split(2), (None, 2));
    }
}
