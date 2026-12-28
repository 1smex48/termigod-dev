//! La revisión de lo que ha hecho un agente: qué ha cambiado, los comentarios del usuario y el
//! lote que se le manda.
//!
//! Aquí solo hay datos: ni git, ni procesos, ni hilos, ni agentes. Quien lo usa saca la foto y los
//! parches con `tg_git`, y lleva el lote al terminal:
//!
//! ```no_run
//! # use std::sync::atomic::AtomicBool;
//! # use std::path::Path;
//! use tg_review::{ChangeSet, Review, Side, TreeId};
//!
//! # fn look(git: &tg_git::Git, store: &tg_git::Store) -> Result<(), Box<dyn std::error::Error>> {
//! let head = git.head_tree(store)?;
//! let photo = git.snapshot(store, &AtomicBool::new(false))?;
//! let patch = git.diff(&head, &photo.tree, &Default::default())?;
//! let (from, to) = (TreeId::from(&head), TreeId::from(&photo.tree));
//! let changes = ChangeSet::read(from, to.clone(), &patch, photo.left_out)?;
//!
//! let mut review = Review::default();
//! let path = Path::new("src/menu.rs");
//! review.add(&changes, path, Side::After, 42..=45, "Que salga del tema.")?;
//! let batch = review.compose(&to, "", |tree, path| {
//!     git.read(&store.tree(tree.as_str()).ok()?, path).ok()?
//! })?;
//! println!("{}", batch.text());
//! # Ok(())
//! # }
//! ```
//!
//! # Lo que cuida
//!
//! - **Lo que se enseña es lo que se manda**, letra a letra: el lote ([`ReviewBatch`]) no se puede
//!   cambiar después de componerlo, y no lleva nada que no se vea. Solo se quedan los cuatro
//!   caracteres que unen o separan dos letras o eligen cómo se dibuja un emoji, de uno en uno y
//!   detrás de algo que se vea.
//! - **Un comentario no se pierde callando.** Si su línea ha cambiado se queda donde estaba, y si se
//!   ha movido va con ella: en los dos casos, con una marca ([`Fate`]).
//! - **Ante la duda, «no se sabe»** ([`Delivery::Unsure`]): de ahí solo se sale porque el agente se
//!   pone a trabajar o porque lo dice el usuario.
//! - **Un parche que no se entiende es un error**, y no un archivo de menos ([`PatchError`]).
//! - **Ni el texto de un comentario ni el código salen en un `Debug` o en un error.**

#![warn(missing_docs)]

mod batch;
mod compare;
mod parse;
mod patch;
mod record;
mod review;
mod text;
mod trace;
mod tree;
mod words;

#[cfg(test)]
mod testing;

pub use batch::{BatchError, MAX_BATCH, MAX_COMMENTS, ReviewBatch};
pub use compare::{Comparison, Comparisons, Scope, TaskStart, Unsaved};
pub use patch::{ChangeSet, Content, FileChange, FileMode, Hunk, Line, LineKind, PatchError};
pub use record::{Loaded, load, save, session_folder};
pub use review::{
    Comment, CommentError, CommentId, CommentState, Delivery, MAX_TEXT, OpenRound, Place, Review,
    Side, Spot, Step, StepError,
};
pub use trace::{Fate, Trace};
pub use tree::TreeId;
pub use words::WordChange;
