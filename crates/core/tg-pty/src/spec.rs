//! Qué se lanza en un pseudoterminal, y cómo.

use std::ffi::OsString;
use std::fmt;
use std::path::PathBuf;

use tg_types::GridSize;

/// Todo lo que hace falta para abrir un pseudoterminal.
///
/// Su `Debug` no enseña los valores del entorno, solo los nombres: ahí van las
/// claves de API, y esto puede acabar en un registro.
#[derive(Clone, PartialEq, Eq)]
pub struct SpawnSpec {
    /// El programa.
    pub command: CommandSpec,
    /// Su carpeta actual, con la ruta completa. El programa la ve tal como está
    /// aquí, menos el prefijo `\\?\` que le pone `Path::canonicalize`, también a
    /// una de la red: se quita si sin él es la misma carpeta, porque hay shells
    /// que no lo entienden.
    pub cwd: PathBuf,
    /// Su entorno completo: el programa ve estas variables y ninguna más. No
    /// se mezcla con el de este proceso ni con el del registro de Windows, ni se
    /// le añade nada: `TERM` y las demás las pone quien llama. De una variable
    /// repetida vale la última; en Windows los nombres no distinguen mayúsculas,
    /// y queda el de la primera.
    pub env: Vec<(OsString, OsString)>,
    /// El tamaño con el que nace. En Windows, como mucho 32 767 columnas y
    /// filas.
    pub size: GridSize,
    /// Cómo se mide la anchura de los glifos.
    pub glyph_width: GlyphWidth,
    /// Qué pasa con los programas al cerrar.
    pub on_close: ClosePolicy,
}

impl fmt::Debug for SpawnSpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let names: Vec<_> = self.env.iter().map(|(name, _)| name).collect();
        f.debug_struct("SpawnSpec")
            .field("command", &self.command)
            .field("cwd", &self.cwd)
            .field("env", &names)
            .field("size", &self.size)
            .field("glyph_width", &self.glyph_width)
            .field("on_close", &self.on_close)
            .finish()
    }
}

/// El programa que se lanza.
///
/// En los dos casos `program` es la ruta completa del archivo, con su
/// extensión. No se busca en el `PATH` ni en la carpeta actual, que puede ser
/// la de un repositorio ajeno: quien sabe qué quiere lanzar da la ruta.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommandSpec {
    /// Programa y argumentos: `tg-pty` monta la línea, y cada argumento le
    /// llega al programa tal como está aquí.
    ///
    /// En Windows eso vale para los programas que leen su línea con las reglas
    /// del runtime de C de Microsoft, que son casi todos. Un `.bat` o un `.cmd`
    /// los lee `cmd.exe`, con otras, y un argumento podría colar una orden: se
    /// rechazan, y van con [`Line`](Self::Line).
    ///
    /// En Unix, un archivo de texto ejecutable que no empieza por `#!` lo
    /// ejecuta `/bin/sh`.
    Args {
        /// La ruta completa.
        program: PathBuf,
        /// Los argumentos, sin el nombre del programa.
        args: Vec<OsString>,
    },
    /// Línea ya montada, para `cmd` y PowerShell, que no siguen las reglas de
    /// comillas habituales. Solo en Windows: en los demás sistemas cada programa
    /// recibe sus argumentos separados, y esto es un error.
    Line {
        /// La ruta completa.
        program: PathBuf,
        /// La línea entera, tal como la recibe el programa: empieza por su
        /// nombre, por ejemplo `cmd.exe /d /s /k ""C:\una ruta\algo.cmd" "a b""`.
        ///
        /// Con `/s`, `cmd` quita las comillas de los dos extremos y deja lo
        /// demás como está. Sin él hace una cosa u otra según lo que lleve la
        /// ruta.
        line: OsString,
    },
}

/// Cómo mide la anchura de los glifos el par de ConPTY empaquetado, que tiene
/// que ser como la mida el núcleo de terminal. Con texto ASCII, CJK y emojis
/// sencillos dan todos lo mismo. Se ignora en Unix.
///
/// Las cifras de cada uno son las de una familia de cuatro unida con ZWJ, que
/// es un solo glifo (nota 0004).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GlyphWidth {
    /// Por grafemas: 2 columnas. Es el que va con libghostty.
    Grapheme,
    /// Como la función `wcswidth`, sumando los puntos de código: 8 columnas.
    Wcswidth,
    /// Como la consola de Windows de siempre: 11 columnas.
    Console,
}

/// Qué pasa con los programas al cerrar un pseudoterminal, a mano o soltándolo.
/// [`Pty::kill`](crate::Pty::kill) no depende de esto: mata siempre el árbol.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ClosePolicy {
    /// Terminal de usuario: cerrar no mata lo lanzado suelto.
    ///
    /// Los programas pegados al terminal reciben el aviso de cierre del
    /// sistema y acaban por él, como al cerrar cualquier ventana de terminal;
    /// los que no lo usan, como una ventana gráfica, siguen vivos. Y uno que
    /// pida soltarse del árbol (en Windows, `CREATE_BREAKAWAY_FROM_JOB`) puede,
    /// y entonces `kill` solo lo alcanza si sigue pegado al terminal. Git Bash
    /// lo pide para todo lo que lanza.
    ///
    /// Un programa puede no hacer caso del aviso, y a uno que esté parado
    /// escribiendo no le llega mientras alguien tenga el lector sin leer: quien
    /// cierra sigue leyendo, espera un plazo al fin de flujo y después llama a
    /// `kill`, que lo trae siempre. En Git Bash hace falta también si queda un
    /// programa de los que siguen vivos: mientras lo esté, el fin de flujo no
    /// llega solo, ni al cerrar ni con `exit`.
    ///
    /// En Unix, el aviso es SIGHUP, con SIGCONT detrás para los que estén
    /// detenidos. Lo reciben el hijo directo y el grupo en primer plano; a los
    /// trabajos en segundo plano de un shell se lo da él, si quiere, y uno
    /// lanzado con `nohup` sigue vivo. `kill` sí los alcanza a todos: mata la
    /// sesión entera, en el grupo que esté cada uno. Lo que se suelta también de
    /// `kill` es lo que pide una sesión propia con `setsid`.
    LeaveDetached,
    /// Sesión de agente: cerrar mata el árbol entero en el momento, y nada
    /// puede soltarse de él. También muere si acaba este proceso, sea como
    /// sea.
    ///
    /// En Windows, lo que se mata al cerrar acaba con el código 1, como con
    /// `kill`; lo que muere porque acabó este proceso lo mata el sistema, y su
    /// código es 0.
    ///
    /// **En Unix no se cumple entero**, porque el sistema no tiene nada como los
    /// jobs de Windows:
    ///
    /// - Cerrar y `kill` matan con SIGKILL la sesión y, además, a los
    ///   descendientes que pidieron la suya. Se escapa el que la pidió si
    ///   **ya había acabado** quien lo lanzó: nada dice de quién era.
    /// - Si acaba este proceso, el sistema cierra el terminal, y mueren el hijo
    ///   directo y lo que esté en primer plano, si hacen caso de SIGHUP. En
    ///   Linux el hijo directo muere siempre, salvo que sea un programa con más
    ///   permisos que este proceso (`setuid`). Lo demás sigue vivo.
    KillTree,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn al_mostrarlo_no_salen_los_valores_del_entorno() {
        let spec = SpawnSpec {
            command: CommandSpec::Args {
                program: "p".into(),
                args: vec!["a".into()],
            },
            cwd: "c".into(),
            env: vec![("CLAVE_DE_API".into(), "secreto".into())],
            size: GridSize::new(80, 24).unwrap(),
            glyph_width: GlyphWidth::Grapheme,
            on_close: ClosePolicy::KillTree,
        };
        let text = format!("{spec:?} {spec:#?}");
        assert!(text.contains("CLAVE_DE_API"), "{text}");
        assert!(!text.contains("secreto"), "{text}");
    }
}
