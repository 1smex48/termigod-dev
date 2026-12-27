//! [`LayoutSpec`]: una disposición ya comprobada, y cómo se comprueba, se
//! escribe y se lee.

use std::collections::BTreeMap;

use serde::{Deserialize, Deserializer, Serialize, Serializer, de};

use super::error::{LayoutError, LayoutPath};
use super::node::{Axis, LayoutNode, PanelSpec, Split, TabGroup};
use crate::PanelId;

/// La disposición de una ventana: qué paneles hay, cómo se reparten el sitio
/// y cuál se ve en cada grupo de pestañas.
///
/// Es un árbol de [`LayoutNode`] que ya pasó la validación. Solo se consigue
/// con [`LayoutSpec::new`], con [`preset`](super::preset()) o deserializando, y
/// las tres vías dan siempre una disposición bien formada; después no se
/// puede cambiar, solo leer. Para cambiarla se saca el árbol con
/// [`into_root`](Self::into_root), se cambia y se vuelve a validar.
///
/// El formato del texto, sus reglas y sus topes están en el
/// [módulo](super).
///
/// ```
/// use tg_types::{Axis, LayoutNode, LayoutSpec, PanelId, PanelKind};
///
/// // Dos terminales, uno al lado del otro; el de la derecha, el doble de ancho.
/// let spec = LayoutSpec::new(LayoutNode::split(
///     Axis::Horizontal,
///     [
///         (1, LayoutNode::panel(PanelId::new(1), PanelKind::Terminal)),
///         (2, LayoutNode::panel(PanelId::new(2), PanelKind::Terminal)),
///     ],
/// ))?;
/// assert_eq!(spec.panels().count(), 2);
///
/// // Con el mismo identificador en los dos, no es una disposición.
/// let repeated = LayoutNode::split(
///     Axis::Horizontal,
///     [
///         (1, LayoutNode::panel(PanelId::new(1), PanelKind::Terminal)),
///         (2, LayoutNode::panel(PanelId::new(1), PanelKind::Terminal)),
///     ],
/// );
/// assert!(LayoutSpec::new(repeated).is_err());
/// # Ok::<(), tg_types::LayoutError>(())
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LayoutSpec {
    root: LayoutNode,
}

impl LayoutSpec {
    /// La versión del formato que se escribe, y la última que se lee.
    ///
    /// Sube cada vez que el formato cambia, sea cual sea el cambio: un campo
    /// nuevo, un tipo de panel nuevo o una regla distinta. Qué trajo cada una
    /// está en el [módulo](super).
    pub const FORMAT_VERSION: u32 = 2;

    /// La versión más antigua que se lee. De ella a
    /// [`FORMAT_VERSION`](Self::FORMAT_VERSION) se leen todas: hay disposiciones
    /// guardadas con cada una.
    pub const OLDEST_VERSION: u32 = 1;

    /// El máximo de niveles de nodos, unos dentro de otros, contando la raíz.
    ///
    /// Como dos divisiones seguidas cambian de eje, 16 niveles son hasta
    /// quince cortes alternos, cada uno dentro de un trozo del anterior:
    /// mucho más de lo que se monta a mano. El tope está para que ni la
    /// lectura ni la validación bajen sin límite por un texto hecho para eso.
    pub const MAX_DEPTH: usize = 16;

    /// El máximo de paneles de una disposición.
    ///
    /// Quien aplica una disposición tiene que crear algo por cada panel: una
    /// vista y, si es un terminal, un proceso. El tope está para que un
    /// archivo con cien mil paneles se rechace al leerlo y no al intentar
    /// abrirlos.
    pub const MAX_PANELS: usize = 1024;

    /// Valida un árbol y lo convierte en una disposición.
    ///
    /// Falla, diciendo qué está mal y dónde, si el árbol incumple alguna
    /// regla del formato (ver el [módulo](super)).
    ///
    /// El árbol entra por valor: si se rechaza, se pierde. Vale con un árbol
    /// de cualquier hondura, también uno montado en memoria con cientos de
    /// miles de niveles: la validación deja de bajar en el tope, y el árbol
    /// rechazado se desmonta nodo a nodo, sin bajar por él, así que ni
    /// validarlo ni soltarlo agotan la pila.
    pub fn new(root: LayoutNode) -> Result<Self, LayoutError> {
        let checked = Checker::default().node(&root, None);
        match checked {
            Ok(()) => Ok(Self { root }),
            Err(error) => {
                // Soltar el árbol sin más bajaría por él una llamada por
                // nivel, y lo rechazado puede tener los niveles que sea.
                root.dismantle();
                Err(error)
            }
        }
    }

    /// Para las disposiciones de fábrica, que se escriben a mano en el
    /// código: un test comprueba que pasan la validación.
    pub(super) fn trusted(root: LayoutNode) -> Self {
        Self { root }
    }

    /// La raíz del árbol.
    pub fn root(&self) -> &LayoutNode {
        &self.root
    }

    /// Devuelve el árbol, para cambiarlo o convertirlo. Lo que se saque de
    /// él tiene que volver a pasar por [`LayoutSpec::new`].
    pub fn into_root(self) -> LayoutNode {
        self.root
    }

    /// Todos los paneles, en el orden del árbol: de izquierda a derecha y de
    /// arriba abajo, y dentro de cada grupo, en el orden de sus pestañas.
    pub fn panels(&self) -> impl Iterator<Item = &PanelSpec> {
        let mut found = Vec::new();
        let mut pending = vec![&self.root];
        while let Some(node) = pending.pop() {
            match node {
                LayoutNode::Split(split) => {
                    pending.extend(split.children.iter().rev().map(|child| &child.node));
                }
                LayoutNode::Tabs(tabs) => found.extend(&tabs.panels),
            }
        }
        found.into_iter()
    }
}

/// El recorrido que valida un árbol.
///
/// Baja por el árbol llamándose a sí mismo, pero nunca más de
/// [`LayoutSpec::MAX_DEPTH`] veces seguidas: el nivel se mira al entrar en
/// cada nodo, antes de mirar nada suyo.
#[derive(Default)]
struct Checker {
    /// Los índices de hijo desde la raíz hasta el nodo que se está mirando.
    path: Vec<usize>,
    /// La ruta de cada grupo de pestañas visto.
    groups: Vec<LayoutPath>,
    /// En qué grupo, de `groups`, se vio cada identificador de panel.
    seen: BTreeMap<PanelId, usize>,
}

impl Checker {
    fn here(&self) -> LayoutPath {
        LayoutPath::from(self.path.clone())
    }

    fn node(&mut self, node: &LayoutNode, parent_axis: Option<Axis>) -> Result<(), LayoutError> {
        // La raíz es el nivel 1 y su ruta está vacía.
        if self.path.len() >= LayoutSpec::MAX_DEPTH {
            return Err(LayoutError::TooDeep {
                at: self.here(),
                max: LayoutSpec::MAX_DEPTH,
            });
        }
        match node {
            LayoutNode::Split(split) => self.split(split, parent_axis),
            LayoutNode::Tabs(tabs) => self.tabs(tabs),
        }
    }

    fn split(&mut self, split: &Split, parent_axis: Option<Axis>) -> Result<(), LayoutError> {
        if parent_axis == Some(split.axis) {
            return Err(LayoutError::SameAxisNesting {
                at: self.here(),
                axis: split.axis,
            });
        }
        if split.children.len() < 2 {
            return Err(LayoutError::SplitTooFewChildren {
                at: self.here(),
                found: split.children.len(),
            });
        }
        if let Some(child) = split.children.iter().position(|child| child.weight == 0) {
            return Err(LayoutError::ZeroWeight {
                at: self.here(),
                child,
            });
        }
        for (index, child) in split.children.iter().enumerate() {
            self.path.push(index);
            self.node(&child.node, Some(split.axis))?;
            self.path.pop();
        }
        Ok(())
    }

    fn tabs(&mut self, tabs: &TabGroup) -> Result<(), LayoutError> {
        if tabs.panels.is_empty() {
            return Err(LayoutError::EmptyTabs { at: self.here() });
        }
        if tabs.active >= tabs.panels.len() {
            return Err(LayoutError::ActiveOutOfRange {
                at: self.here(),
                active: tabs.active,
                panels: tabs.panels.len(),
            });
        }
        let group = self.groups.len();
        self.groups.push(self.here());
        for panel in &tabs.panels {
            if self.seen.len() >= LayoutSpec::MAX_PANELS {
                return Err(LayoutError::TooManyPanels {
                    max: LayoutSpec::MAX_PANELS,
                });
            }
            if let Some(first) = self.seen.insert(panel.id, group) {
                return Err(LayoutError::DuplicatePanelId {
                    id: panel.id,
                    first: self.groups.get(first).cloned().unwrap_or_default(),
                    second: self.here(),
                });
            }
        }
        Ok(())
    }
}

impl Serialize for LayoutSpec {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        SpecOut {
            version: Self::FORMAT_VERSION,
            root: &self.root,
        }
        .serialize(serializer)
    }
}

/// Lo que se escribe: la versión delante, para que quien lo lea sepa cuanto
/// antes si lo entiende.
#[derive(Serialize)]
#[serde(rename = "LayoutSpec")]
struct SpecOut<'a> {
    version: u32,
    root: &'a LayoutNode,
}

impl<'de> Deserialize<'de> for LayoutSpec {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let SpecIn {
            version: KnownVersion,
            root,
        } = SpecIn::deserialize(deserializer)?;
        Self::new(root).map_err(de::Error::custom)
    }
}

/// Lo que se lee, antes de validarlo.
///
/// `expecting` es lo que `serde` dice que esperaba cuando encuentra otra
/// cosa; sin él diría el nombre de este tipo, que es privado.
#[derive(Deserialize)]
#[serde(
    rename = "LayoutSpec",
    deny_unknown_fields,
    expecting = "una disposición (un objeto con `version` y `root`)"
)]
struct SpecIn {
    version: KnownVersion,
    root: LayoutNode,
}

/// El número de versión, que solo se deja leer si es de los que se entienden.
///
/// No guarda cuál era: lo escrito en una versión anterior se lee con la misma
/// forma y las mismas reglas, porque cada una solo ha añadido algo a la de antes.
/// Si una quita o cambia algo, hará falta saberlo.
///
/// Falla en cuanto se lee. Como `version` se escribe delante de `root`, un
/// texto de un formato posterior se rechaza por su versión antes de intentar
/// leer un árbol con una forma que no se conoce.
struct KnownVersion;

impl<'de> Deserialize<'de> for KnownVersion {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let found = u32::deserialize(deserializer)?;
        if (LayoutSpec::OLDEST_VERSION..=LayoutSpec::FORMAT_VERSION).contains(&found) {
            Ok(Self)
        } else {
            Err(de::Error::custom(LayoutError::UnsupportedVersion { found }))
        }
    }
}
