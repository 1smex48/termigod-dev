//! La disposición de una ventana: qué paneles hay, cómo se reparten el sitio
//! y cuál se ve en cada grupo de pestañas.
//!
//! [`LayoutSpec`] es un formato propio. No nombra nada de la biblioteca con
//! la que se pinta la ventana: la capa de vista lo convierte a lo que ella
//! use para pintar y, al guardar, de vuelta. Así una disposición guardada
//! sigue valiendo aunque esa biblioteca cambie.
//!
//! # Forma
//!
//! Una disposición es un árbol. Cada nodo ([`LayoutNode`]) es una de dos
//! cosas:
//!
//! - Una **división** ([`Split`]): reparte su sitio entre dos o más hijos, a
//!   lo ancho o a lo alto ([`Axis`]). Cada hijo ([`SplitChild`]) lleva su
//!   peso, que es su tamaño relativo a sus hermanos.
//! - Un **grupo de pestañas** ([`TabGroup`]): uno o más paneles en el mismo
//!   sitio, con el índice del que se ve.
//!
//! Un **panel** ([`PanelSpec`]) lleva un identificador
//! ([`PanelId`](crate::PanelId)) y qué es ([`PanelKind`]).
//!
//! En JSON, dos terminales en pestañas a la izquierda y el panel de una sesión
//! de agente a la derecha, con el doble de ancho:
//!
//! ```json
//! {
//!   "version": 3,
//!   "root": {
//!     "split": {
//!       "axis": "horizontal",
//!       "children": [
//!         {
//!           "weight": 1,
//!           "node": {
//!             "tabs": {
//!               "active": 1,
//!               "panels": [
//!                 { "id": 1, "kind": "terminal" },
//!                 { "id": 4, "kind": "terminal" }
//!               ]
//!             }
//!           }
//!         },
//!         {
//!           "weight": 2,
//!           "node": {
//!             "tabs": { "active": 0, "panels": [{ "id": 5, "kind": { "session": 7 } }] }
//!           }
//!         }
//!       ]
//!     }
//!   }
//! }
//! ```
//!
//! # Versiones
//!
//! Se escribe siempre en la última, [`LayoutSpec::FORMAT_VERSION`], y se leen
//! todas desde [`LayoutSpec::OLDEST_VERSION`]: lo que alguien tiene guardado no
//! se pierde al cambiar el formato.
//!
//! | Versión | Qué trajo |
//! |---|---|
//! | 1 | La primera: divisiones, grupos y paneles `terminal`, `editor` y `agents` |
//! | 2 | El panel de una sesión, `{ "session": 7 }` |
//! | 3 | El de la revisión de una sesión, `{ "review": 7 }` |
//!
//! Las de antes se leen con las reglas de la última. Si en una hay, puesto a mano, un
//! panel que entonces no existía, vale igual: se entiende entera.
//!
//! # Qué es una disposición mal formada
//!
//! [`LayoutSpec::new`] y la deserialización rechazan lo mismo, con un
//! [`LayoutError`] que dice qué está mal y dónde:
//!
//! - Una versión anterior a [`LayoutSpec::OLDEST_VERSION`] o posterior a
//!   [`LayoutSpec::FORMAT_VERSION`].
//! - Una división con menos de dos hijos. Sin hijos no hay nada que pintar, y
//!   con uno solo la división sobra: se escribe el hijo en su sitio.
//! - Un peso 0. Los negativos, los que tienen decimales, los infinitos y los
//!   que no son un número no se pueden escribir, porque el peso es un entero
//!   sin signo. Tampoco puede haber más pesos que hijos ni menos, porque cada
//!   peso va con su hijo.
//! - Una división que es hija directa de otra con el mismo eje. Es otra
//!   manera de escribir una sola división con más hijos, y se pide la forma
//!   corta para que cada reparto tenga una sola escritura.
//! - Un grupo de pestañas sin paneles, o con una pestaña activa que no es
//!   ninguno de sus paneles.
//! - Dos paneles con el mismo identificador, estén donde estén.
//! - Más de [`LayoutSpec::MAX_DEPTH`] niveles de nodos, unos dentro de otros,
//!   o más de [`LayoutSpec::MAX_PANELS`] paneles.
//!
//! De ahí sale que una disposición tiene siempre al menos un panel. Una
//! ventana sin ninguno no es una disposición: qué se hace al cerrar el último
//! lo decide quien pinta la ventana.
//!
//! No se mira si la sesión de un panel existe, ni si la llevan dos: ver
//! [`PanelKind::Session`] y [`PanelKind::Review`].
//!
//! Los pesos no tienen unidad, así que `[1, 3]` y `[250, 750]` reparten igual
//! y no se consideran iguales al comparar dos disposiciones.
//!
//! # Al leer un texto
//!
//! Además de lo anterior, al deserializar se rechaza, con el mensaje del
//! formato que se esté leyendo:
//!
//! - **Un campo que no existe**, en cualquier nivel. No se ignora: en un
//!   archivo editado a mano es casi siempre una errata, y si viniera de una
//!   versión posterior, saltárselo sería leer la disposición a medias.
//! - Un campo que falta o que está repetido, y un número que no cabe en su
//!   tipo.
//!
//! Estos rechazos por la forma no los escribe este crate, sino `serde` y el
//! lector, y llegan en inglés: «unknown field `extra`, expected `version` or
//! `root`». También es del lector lo que va detrás de cualquier mensaje para
//! decir el sitio en el texto («at line 1 column 12»), incluidos los de
//! [`LayoutError`], que sí están en español. Quien enseñe uno de estos
//! errores a una persona lo envuelve en un mensaje en español y saca el
//! sitio del propio error del lector (con `serde_json`, `line()` y
//! `column()`), no de su texto.
//!
//! La versión se comprueba en cuanto se lee. Como se escribe delante de la
//! raíz, un texto de un formato posterior se rechaza diciendo su versión, y
//! no por lo primero de su forma que no se entienda. Un texto sin versión se
//! rechaza: no se supone ninguna.
//!
//! El tope de niveles se aplica mientras se lee, nodo a nodo, y no después:
//! un texto con cien mil nodos unos dentro de otros se rechaza en el nivel 17
//! sin haber bajado más.

mod error;
mod node;
mod preset;
mod spec;

#[cfg(test)]
mod tests;

pub use error::{LayoutError, LayoutPath};
pub use node::{Axis, LayoutNode, PanelKind, PanelSpec, Split, SplitChild, TabGroup};
pub use preset::{Surface, preset};
pub use spec::LayoutSpec;
