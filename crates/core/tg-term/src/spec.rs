//! Lo que hace falta para abrir un terminal, y el tema.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use tg_pty::{ClosePolicy, CommandSpec, GlyphWidth, SpawnSpec};
use tg_types::GridSize;
use tg_vt::{CellPixels, ColorScheme, InputConfig, TerminalColors, TerminalOptions};

use crate::HiddenQueries;

/// Todo lo que hace falta para abrir un terminal.
///
/// Se serializa entero, porque en el hito 4 el terminal vive en otro proceso.
/// **Lleva el entorno del programa**, donde van las claves de API: su `Debug` no
/// lo enseña, pero lo que se serializa sí lo lleva.
///
/// Tres cosas de aquí dentro van juntas y las decide quien abre:
/// `spawn.glyph_width` y `options.grapheme_clustering` tienen que medir igual
/// los glifos ([`GlyphWidth::Grapheme`] con `true`), y
/// `options.resize_pulls_scrollback` es la constante del backend para este
/// sistema.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OpenSpec {
    /// Qué se lanza, dónde, con qué entorno, de qué tamaño y qué pasa al cerrar.
    /// `TERM`, `COLORTERM` y las demás variables las pone quien abre.
    #[serde(with = "SpawnSpecDef")]
    pub spawn: SpawnSpec,
    /// Lo que mide una celda.
    pub cell_px: CellPixels,
    /// Las opciones del núcleo.
    pub options: TerminalOptions,
    /// Qué formatos de teclado se usan si el programa los pide.
    pub input: InputConfig,
    /// El tema. No hay terminal sin colores: un programa puede preguntarlos nada
    /// más nacer.
    pub theme: Theme,
    /// Si hay que grabar la sesión, en qué carpeta: se crea si no existe, y la
    /// grabación es un archivo nuevo. Es para depurar, y se reproduce con
    /// [`replay`](crate::recording::replay).
    ///
    /// **Lleva todo lo que salga por el terminal, que puede tener datos privados**,
    /// también lo que el programa repita al teclear, y la ruta de un shell que la
    /// ponga en el título. Aparte de eso no lleva lo que se teclea, ni el programa,
    /// sus argumentos, su carpeta o su entorno. En Linux y macOS solo la
    /// puede leer su dueño; en Windows, quien pueda leer esa carpeta.
    ///
    /// Grabar no para el terminal nunca. Si el disco falla o no da abasto, o si la
    /// grabación pasa de 256 MiB, se corta, y quien mira el terminal recibe un aviso
    /// ([`TermEvent::Notification`](tg_vt::TermEvent::Notification)) que lo dice.
    #[serde(with = "any_optional_path")]
    pub record_to: Option<PathBuf>,
    /// Las consultas del programa que no le llegan al núcleo. Lo normal es
    /// ninguna.
    pub hidden_queries: HiddenQueries,
}

/// El tema de la app, en lo que le importa a un terminal: lo que contesta a los
/// programas que lo preguntan. La vista pinta con sus propios colores.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Theme {
    /// Si es claro u oscuro.
    pub scheme: ColorScheme,
    /// El texto, el fondo, el cursor y la paleta.
    pub colors: TerminalColors,
}

// Los tipos de `tg-pty` no se serializan: solo hace falta aquí. Cada una de
// estas es la copia de uno, y si deja de coincidir con él no compila.

#[derive(Serialize, Deserialize)]
#[serde(remote = "SpawnSpec")]
struct SpawnSpecDef {
    #[serde(with = "CommandSpecDef")]
    command: CommandSpec,
    #[serde(with = "any_path")]
    cwd: PathBuf,
    env: Vec<(OsString, OsString)>,
    size: GridSize,
    #[serde(with = "GlyphWidthDef")]
    glyph_width: GlyphWidth,
    #[serde(with = "ClosePolicyDef")]
    on_close: ClosePolicy,
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "CommandSpec")]
enum CommandSpecDef {
    Args {
        #[serde(with = "any_path")]
        program: PathBuf,
        args: Vec<OsString>,
    },
    Line {
        #[serde(with = "any_path")]
        program: PathBuf,
        line: OsString,
    },
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "GlyphWidth")]
enum GlyphWidthDef {
    Grapheme,
    Wcswidth,
    Console,
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "ClosePolicy")]
enum ClosePolicyDef {
    LeaveDetached,
    KillTree,
}

/// Una ruta, aunque su nombre no sea texto válido: `serde` solo admite las que
/// lo son.
mod any_path {
    use serde::{Deserializer, Serializer};

    use super::*;

    pub fn serialize<S: Serializer>(path: &Path, serializer: S) -> Result<S::Ok, S::Error> {
        path.as_os_str().serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<PathBuf, D::Error> {
        OsString::deserialize(deserializer).map(PathBuf::from)
    }
}

/// Lo mismo, si la hay.
mod any_optional_path {
    use serde::{Deserializer, Serializer};

    use super::*;

    pub fn serialize<S: Serializer>(
        path: &Option<PathBuf>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        path.as_deref().map(Path::as_os_str).serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<PathBuf>, D::Error> {
        Ok(Option::<OsString>::deserialize(deserializer)?.map(PathBuf::from))
    }
}
