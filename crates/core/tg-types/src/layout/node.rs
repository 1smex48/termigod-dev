//! Las piezas con las que se monta el árbol de una disposición.
//!
//! Son datos sin reglas: se pueden montar y leer piezas mal formadas. La
//! validación está en [`LayoutSpec`], que es lo único que se guarda y se
//! aplica.

use std::cell::Cell;

use serde::{Deserialize, Deserializer, Serialize, de};

use super::LayoutSpec;
use super::error::TooDeepText;
use crate::{PanelId, SessionId};

/// En qué sentido reparte una división el sitio entre sus hijos.
///
/// Se serializa como `"horizontal"` o `"vertical"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Axis {
    /// Los hijos se reparten el ancho: van uno al lado del otro, de izquierda
    /// a derecha, separados por líneas verticales.
    Horizontal,
    /// Los hijos se reparten el alto: van uno encima del otro, de arriba
    /// abajo, separados por líneas horizontales.
    Vertical,
}

/// Qué es un panel.
///
/// Se serializa como `"terminal"`, `"editor"`, `"agents"`, `{"session":7}` o
/// `{"review":7}`.
///
/// La zona del editor y la de los agentes están en las disposiciones desde el
/// principio, para que las tres de fábrica ya tengan su forma, y se pintan
/// vacías hasta que haya algo que poner en ellas. Son paneles y no huecos del
/// árbol para que cualquier capa de vista los conserve al guardar y al
/// restaurar como conserva los demás.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PanelKind {
    /// Un terminal.
    Terminal,
    /// La zona del editor.
    Editor,
    /// La zona de los agentes: la barra con todas las sesiones.
    Agents,
    /// El terminal de una sesión de agente, y de cuál.
    ///
    /// Aquí no se mira si existe: una disposición guardada se lee igual aunque
    /// su sesión ya no esté, o aunque la lleven dos paneles. Qué se hace
    /// entonces es de quien la aplica.
    Session(SessionId),
    /// La revisión de lo que ha cambiado una sesión de agente, y de cuál.
    ///
    /// Es otro panel que el de la sesión: puede estar uno sin el otro, o los dos.
    /// Tampoco aquí se mira si la sesión existe ni si se repite.
    Review(SessionId),
}

/// Un panel: una pestaña de un grupo.
///
/// Se serializa como `{"id":1,"kind":"terminal"}`, y los que son de una sesión,
/// como `{"id":5,"kind":{"session":7}}` y `{"id":6,"kind":{"review":7}}`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PanelSpec {
    /// Su identificador. No se repite dentro de una disposición.
    pub id: PanelId,
    /// Qué es.
    pub kind: PanelKind,
}

impl PanelSpec {
    /// Crea un panel con ese identificador y ese tipo.
    pub const fn new(id: PanelId, kind: PanelKind) -> Self {
        Self { id, kind }
    }
}

/// Un grupo de pestañas: varios paneles en el mismo sitio, de los que se ve
/// uno.
///
/// Se serializa como `{"active":0,"panels":[...]}`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TabGroup {
    /// El índice, contando desde 0, del panel que se ve. En una disposición
    /// válida es menor que el número de paneles.
    pub active: usize,
    /// Los paneles, en el orden de sus pestañas. En una disposición válida
    /// hay al menos uno.
    pub panels: Vec<PanelSpec>,
}

/// Una división: reparte su sitio entre sus hijos, a lo ancho o a lo alto.
///
/// Se serializa como `{"axis":"horizontal","children":[...]}`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Split {
    /// El sentido del reparto.
    pub axis: Axis,
    /// Los hijos, de izquierda a derecha o de arriba abajo. En una
    /// disposición válida hay al menos dos y ninguno es una división con
    /// este mismo eje.
    pub children: Vec<SplitChild>,
}

impl Split {
    /// La suma de los pesos de los hijos. El sitio de un hijo es su peso
    /// partido por esta suma.
    ///
    /// No desborda con ningún número de hijos que quepa en la memoria.
    pub fn total_weight(&self) -> u64 {
        self.children
            .iter()
            .map(|child| u64::from(child.weight))
            .sum()
    }
}

/// Un hijo de una división, con el sitio que le toca.
///
/// Se serializa como `{"weight":3,"node":{...}}`. El peso va con su hijo, y
/// no en una lista aparte, para que no pueda haber más pesos que hijos ni
/// menos.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SplitChild {
    /// El peso: el tamaño relativo a sus hermanos. Con pesos 1 y 3, el
    /// primero se queda con la cuarta parte del sitio y el segundo con el
    /// resto. No tiene unidad: `[1, 3]` y `[250, 750]` reparten igual. Es un
    /// entero para que no exista un tamaño negativo, infinito o que no sea
    /// un número; en una disposición válida no es 0.
    pub weight: u16,
    /// El hijo.
    pub node: LayoutNode,
}

/// Un nodo del árbol de una disposición: una división o un grupo de pestañas.
///
/// Se serializa como `{"split":{...}}` o `{"tabs":{...}}`.
///
/// Es una pieza sin reglas: se puede montar o deserializar un nodo mal
/// formado. Lo que no se puede es sacar de él un [`LayoutSpec`]. Lo único que
/// se comprueba al deserializar un nodo es el tope de niveles
/// ([`LayoutSpec::MAX_DEPTH`]), para que un texto con miles de nodos unos
/// dentro de otros se rechace en vez de agotar la pila.
///
/// Ese tope protege la lectura, y el de [`LayoutSpec::new`], la validación.
/// Comparar, copiar, escribir o soltar un nodo baja por todo el árbol sin
/// tope, como en cualquier árbol: quien monte en memoria uno de miles de
/// niveles puede agotar la pila con esas operaciones, y eso mata el proceso.
/// Uno leído de un texto, o sacado de un [`LayoutSpec`], no pasa de 16. Con
/// un árbol montado en memoria que pueda pasar de ahí, lo seguro es dárselo
/// a [`LayoutSpec::new`] sin hacer antes nada de lo anterior: lo recibe por
/// valor y, si lo rechaza, lo desmonta sin bajar por él.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LayoutNode {
    /// Una división.
    Split(Split),
    /// Un grupo de pestañas.
    Tabs(TabGroup),
}

impl LayoutNode {
    /// Una división con ese eje y esos hijos, cada uno con su peso delante.
    pub fn split(axis: Axis, children: impl IntoIterator<Item = (u16, LayoutNode)>) -> Self {
        Self::Split(Split {
            axis,
            children: children
                .into_iter()
                .map(|(weight, node)| SplitChild { weight, node })
                .collect(),
        })
    }

    /// Un grupo de pestañas con esos paneles y esa pestaña activa.
    pub fn tabs(active: usize, panels: impl IntoIterator<Item = PanelSpec>) -> Self {
        Self::Tabs(TabGroup {
            active,
            panels: panels.into_iter().collect(),
        })
    }

    /// Un grupo con un solo panel.
    pub fn panel(id: PanelId, kind: PanelKind) -> Self {
        Self::tabs(0, [PanelSpec::new(id, kind)])
    }

    /// Suelta el árbol sin bajar por él: saca los hijos de cada división a
    /// una lista de pendientes, y así cada nodo se suelta ya sin hijos.
    ///
    /// Soltarlo sin más, como suelta Rust cualquier árbol, es una llamada
    /// dentro de otra por cada nivel, y con unos miles agota la pila. Lo usa
    /// [`LayoutSpec::new`] con el árbol que rechaza, que es el único que
    /// puede pasar del tope de niveles.
    pub(super) fn dismantle(self) {
        let mut pending = vec![self];
        while let Some(node) = pending.pop() {
            if let Self::Split(split) = node {
                pending.extend(split.children.into_iter().map(|child| child.node));
            }
        }
    }
}

/// La forma de [`LayoutNode`] en el texto. `serde` lee este tipo, que es el
/// que se deriva; [`LayoutNode`] lo envuelve para contar niveles.
///
/// `expecting` es lo que `serde` dice que esperaba cuando encuentra otra
/// cosa; sin él diría el nombre de este tipo, que es privado.
#[derive(Deserialize)]
#[serde(
    rename = "LayoutNode",
    rename_all = "snake_case",
    expecting = "un nodo de disposición (`split` o `tabs`)"
)]
enum NodeWire {
    Split(Split),
    Tabs(TabGroup),
}

impl<'de> Deserialize<'de> for LayoutNode {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        // Un hijo es otro nodo, así que esta función se llama a sí misma una
        // vez por nivel. El contador corta antes de bajar del tope: con un
        // texto hostil no se pasa de `MAX_DEPTH` llamadas anidadas, lea quien
        // lea y tenga o no su propio límite.
        let Some(_level) = ReadLevel::enter() else {
            return Err(de::Error::custom(TooDeepText(LayoutSpec::MAX_DEPTH)));
        };
        Ok(match NodeWire::deserialize(deserializer)? {
            NodeWire::Split(split) => Self::Split(split),
            NodeWire::Tabs(tabs) => Self::Tabs(tabs),
        })
    }
}

thread_local! {
    /// Cuántos nodos se están leyendo en este hilo, unos dentro de otros.
    static NODES_BEING_READ: Cell<usize> = const { Cell::new(0) };
}

/// Un nivel de lectura abierto: cuenta uno más mientras vive y lo descuenta
/// al soltarse, acabe la lectura bien o mal.
struct ReadLevel;

impl ReadLevel {
    /// Abre un nivel, o devuelve `None` si ya están abiertos todos los que
    /// admite una disposición.
    ///
    /// Si el hilo está acabando y el contador ya no existe, tampoco lo abre:
    /// se rechaza antes que leer sin tope.
    fn enter() -> Option<Self> {
        NODES_BEING_READ
            .try_with(|open| {
                if open.get() >= LayoutSpec::MAX_DEPTH {
                    return None;
                }
                open.set(open.get() + 1);
                Some(Self)
            })
            .ok()
            .flatten()
    }
}

impl Drop for ReadLevel {
    fn drop(&mut self) {
        // Si el hilo está acabando y el contador ya no existe, no hay nada
        // que descontar.
        let _ = NODES_BEING_READ.try_with(|open| open.set(open.get().saturating_sub(1)));
    }
}
