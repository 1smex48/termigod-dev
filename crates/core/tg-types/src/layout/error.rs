//! Por qué se rechaza una disposición, y en qué sitio del árbol.

use std::fmt;

use super::node::Axis;
use crate::PanelId;

/// Dónde está un nodo dentro del árbol de una disposición.
///
/// Es la lista de índices de hijo que hay que seguir desde la raíz: vacía es
/// la raíz, `[1, 0]` es el primer hijo del segundo hijo de la raíz. Todos los
/// nodos del camino, menos quizá el último, son divisiones.
///
/// Se muestra como se llega a ese nodo en el JSON, para que quien edite el
/// archivo a mano lo encuentre: `root.split.children[1].node`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct LayoutPath(Vec<usize>);

impl LayoutPath {
    /// La raíz del árbol.
    pub const fn root() -> Self {
        Self(Vec::new())
    }

    /// Los índices de hijo, desde la raíz.
    pub fn indices(&self) -> &[usize] {
        &self.0
    }
}

impl From<Vec<usize>> for LayoutPath {
    fn from(indices: Vec<usize>) -> Self {
        Self(indices)
    }
}

impl fmt::Display for LayoutPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("root")?;
        for index in &self.0 {
            write!(f, ".split.children[{index}].node")?;
        }
        Ok(())
    }
}

/// Por qué una disposición no es válida.
///
/// Lo devuelve [`LayoutSpec::new`](super::LayoutSpec::new). Al deserializar,
/// el mismo rechazo llega como el error del formato que se esté leyendo (con
/// `serde_json`, un `serde_json::Error`), con este mismo mensaje. Detrás
/// puede ir la línea y la columna, que pone el lector, en inglés («at line 1
/// column 12»), si el fallo salta mientras todavía lee: `serde_json` las
/// pone con la versión y con el tope de niveles, y con las demás reglas, que
/// se miran con el árbol ya leído, solo si la disposición va dentro de otro
/// valor.
///
/// Se informa de un solo fallo, el primero que se encuentra recorriendo el
/// árbol de arriba abajo: de cada nodo se mira primero lo suyo y después sus
/// hijos, de izquierda a derecha.
///
/// Cada mensaje dice qué está mal y dónde, con el sitio escrito como se llega
/// a él en el JSON (ver [`LayoutPath`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LayoutError {
    /// El número de versión del formato no es de los que esta versión de
    /// Termigod entiende. Solo puede pasar al deserializar.
    UnsupportedVersion {
        /// La versión que traía el texto.
        found: u32,
    },
    /// Hay más niveles de nodos, unos dentro de otros, que
    /// [`LayoutSpec::MAX_DEPTH`](super::LayoutSpec::MAX_DEPTH).
    TooDeep {
        /// El primer nodo que está un nivel por debajo del tope.
        at: LayoutPath,
        /// El tope.
        max: usize,
    },
    /// Hay más paneles que
    /// [`LayoutSpec::MAX_PANELS`](super::LayoutSpec::MAX_PANELS).
    TooManyPanels {
        /// El tope.
        max: usize,
    },
    /// Una división tiene menos de dos hijos.
    SplitTooFewChildren {
        /// La división.
        at: LayoutPath,
        /// Cuántos hijos tiene: ninguno o uno.
        found: usize,
    },
    /// Un hijo de una división tiene peso cero.
    ZeroWeight {
        /// La división.
        at: LayoutPath,
        /// El índice del hijo, contando desde 0.
        child: usize,
    },
    /// Una división es hija directa de otra con el mismo eje.
    SameAxisNesting {
        /// La división hija.
        at: LayoutPath,
        /// El eje de las dos.
        axis: Axis,
    },
    /// Un grupo de pestañas no tiene ningún panel.
    EmptyTabs {
        /// El grupo.
        at: LayoutPath,
    },
    /// La pestaña activa de un grupo no es ninguno de sus paneles.
    ActiveOutOfRange {
        /// El grupo.
        at: LayoutPath,
        /// El índice que traía, contando desde 0.
        active: usize,
        /// Cuántos paneles tiene el grupo.
        panels: usize,
    },
    /// Dos paneles llevan el mismo identificador.
    DuplicatePanelId {
        /// El identificador repetido.
        id: PanelId,
        /// El grupo del primer panel que lo lleva.
        first: LayoutPath,
        /// El grupo del segundo. Puede ser el mismo.
        second: LayoutPath,
    },
}

impl fmt::Display for LayoutError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedVersion { found } => write!(
                f,
                "en `version`: la versión {found} del formato de disposición es desconocida; \
                 esta versión de Termigod solo entiende de la {} a la {}",
                super::LayoutSpec::OLDEST_VERSION,
                super::LayoutSpec::FORMAT_VERSION
            ),
            Self::TooDeep { at, max } => write!(
                f,
                "{}; el primer nodo que sobra es `{at}`",
                TooDeepText(*max)
            ),
            Self::TooManyPanels { max } => {
                write!(f, "la disposición tiene más de {max} paneles")
            }
            Self::SplitTooFewChildren { at, found } => write!(
                f,
                "en `{at}.split.children`: una división necesita al menos 2 hijos y tiene {found}"
            ),
            Self::ZeroWeight { at, child } => write!(
                f,
                "en `{at}.split.children[{child}].weight`: el peso de un hijo no puede ser 0"
            ),
            Self::SameAxisNesting { at, axis } => {
                let axis = match axis {
                    Axis::Horizontal => "horizontal",
                    Axis::Vertical => "vertical",
                };
                write!(
                    f,
                    "en `{at}`: una división {axis} no puede ser hija directa de otra división \
                     {axis}; sus hijos se escriben en la de arriba"
                )
            }
            Self::EmptyTabs { at } => write!(
                f,
                "en `{at}.tabs.panels`: un grupo de pestañas necesita al menos un panel"
            ),
            Self::ActiveOutOfRange { at, active, panels } => write!(
                f,
                "en `{at}.tabs.active`: el índice de la pestaña activa es {active} y tiene que \
                 ser menor que el número de paneles del grupo, que es {panels}"
            ),
            Self::DuplicatePanelId { id, first, second } => write!(
                f,
                "en `{second}.tabs.panels`: el identificador de panel {} ya está en \
                 `{first}.tabs.panels`",
                id.get()
            ),
        }
    }
}

impl std::error::Error for LayoutError {}

/// La frase de «demasiados niveles», sin el sitio.
///
/// La comparten [`LayoutError::TooDeep`] y el tope que se aplica mientras se
/// lee un texto, que salta antes de que haya árbol y por eso no tiene ruta
/// que dar: ahí el sitio lo pone el lector, con línea y columna.
pub(super) struct TooDeepText(pub(super) usize);

impl fmt::Display for TooDeepText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "la disposición tiene más de {} niveles de anidamiento",
            self.0
        )
    }
}
