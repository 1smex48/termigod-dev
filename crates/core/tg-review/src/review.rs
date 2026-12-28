//! Los comentarios de una revisión, los archivos vistos y en qué ha quedado cada lote.
//!
//! **Los comentarios de un lote van juntos**: el estado es de la ronda, y no de cada uno, así que no
//! hay forma de escribir que de un mismo lote uno esté mandado y otro no. Tampoco que haya dos
//! rondas sin resolver, porque solo cabe una ([`Review::open`]).

use std::collections::BTreeSet;
use std::fmt;
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use tg_settings::store::Version;

use crate::batch::BatchError;
use crate::text::clean;
use crate::{ChangeSet, Content, Fate, FileChange, ReviewBatch, TreeId};

#[cfg(test)]
mod tests;

/// Lo más largo que puede ser un comentario, en bytes: lo que cabe en un lote. Uno mayor no se
/// podría mandar nunca.
pub const MAX_TEXT: usize = crate::MAX_BATCH;

/// Todo lo que el usuario ha puesto en la revisión de una sesión. Se guarda con
/// [`save`](crate::save).
///
/// # Con cada foto nueva
///
/// Se pregunta desde qué fotos hay que seguir los comentarios ([`behind`](Self::behind)), y con el
/// parche de cada una a la nueva, [`follow`](Self::follow). Si alguna ya no está,
/// [`lose`](Self::lose). Lo que se quede sin seguir sigue saliendo en `behind`: no se pierde.
///
/// # Al mandar un lote
///
/// [`compose`](Self::compose), que es la vista previa; [`start`](Self::start), con ese mismo lote;
/// guardar; escribirlo en el terminal; y [`step`](Self::step) con lo que haya pasado, y guardar
/// otra vez.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "Saved", into = "Saved")]
pub struct Review(pub(crate) Saved);

/// Lo que va en `review.json`. De aquí a un [`Review`] se pasa comprobándolo.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Saved {
    pub(crate) version: Version<1, 1>,
    /// Los últimos números que se han dado. No se repite ninguno, ni el de uno borrado: un aviso
    /// que llegue tarde no puede acabar en otro.
    pub(crate) last_comment: u64,
    pub(crate) last_round: u32,
    pub(crate) comments: Vec<Comment>,
    pub(crate) seen: Vec<Seen>,
    /// La ronda que no está resuelta.
    pub(crate) open: Option<OpenRound>,
    /// La última mandada.
    pub(crate) sent: Option<SentRound>,
}

/// El número de un comentario. No se repite en la misma revisión, tampoco el de uno borrado.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct CommentId(pub(crate) u64);

impl CommentId {
    /// Devuelve el valor numérico.
    pub const fn get(self) -> u64 {
        self.0
    }
}

/// De qué lado de una comparación es una línea.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Side {
    /// De lo de ahora.
    After,
    /// De lo de antes: una que se ha quitado.
    Before,
}

/// Unas líneas de un archivo de una foto.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Spot {
    /// Qué foto.
    pub tree: TreeId,
    /// La ruta que tiene en ella, desde la raíz.
    pub path: PathBuf,
    /// Qué líneas, contando desde la 1.
    pub lines: RangeInclusive<u32>,
}

/// Dónde está ahora lo que se comentó.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Place {
    /// En lo de ahora.
    Now {
        /// Qué líneas son en la última foto en la que se ha mirado. Si no es la última que hay, su
        /// archivo no ha entrado en ella y pueden haber cambiado: hay que decirlo.
        at: Spot,
        /// Si siguen siendo las que se comentaron. Si no, hay que enseñar también las de entonces,
        /// que están en [`Comment::origin`].
        fate: Fate,
    },
    /// Son líneas de antes, de un lado que ya no cambia: se quedan donde se escribieron, en
    /// [`Comment::origin`].
    Before {
        /// Si se habían quitado todas al escribirlo. Pueden haber vuelto: eso no se mira.
        removed: bool,
    },
}

/// Un comentario del usuario.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Comment {
    pub(crate) id: CommentId,
    pub(crate) origin: Spot,
    pub(crate) place: Place,
    pub(crate) text: String,
    /// En qué lote va. `None` es que es un borrador.
    pub(crate) round: Option<u32>,
}

/// Sin su texto, que es del usuario.
impl fmt::Debug for Comment {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Comment")
            .field("id", &self.id)
            .field("origin", &self.origin)
            .field("place", &self.place)
            .field("text", &format_args!("{} bytes", self.text.len()))
            .field("round", &self.round)
            .finish()
    }
}

impl Comment {
    /// Su número.
    pub fn id(&self) -> CommentId {
        self.id
    }

    /// Dónde se escribió, que no cambia. Las líneas de entonces se leen de esa foto.
    pub fn origin(&self) -> &Spot {
        &self.origin
    }

    /// Dónde está ahora.
    pub fn place(&self) -> &Place {
        &self.place
    }

    /// De qué lado es.
    pub fn side(&self) -> Side {
        match self.place {
            Place::Now { .. } => Side::After,
            Place::Before { .. } => Side::Before,
        }
    }

    /// Lo que ha escrito el usuario, tal cual.
    pub fn text(&self) -> &str {
        &self.text
    }
}

/// Cómo está un comentario.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CommentState {
    /// No se ha mandado. Se puede cambiar.
    Draft,
    /// Su lote se está mandando.
    Sending {
        /// Qué lote.
        round: u32,
    },
    /// Su lote está en el cuadro del agente, sin mandar.
    Pasted {
        /// Qué lote.
        round: u32,
    },
    /// Su lote le ha llegado al agente.
    Sent {
        /// Qué lote.
        round: u32,
    },
    /// No se sabe si le ha llegado.
    Unsure {
        /// Qué lote.
        round: u32,
    },
}

/// Cómo está un lote que no está resuelto.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Delivery {
    /// Se está mandando.
    Sending,
    /// Está en el cuadro del agente, y falta el Intro.
    Pasted,
    /// No se sabe si le ha llegado.
    Unsure,
}

/// El lote que no está resuelto. Mientras lo haya no se puede componer otro: iría encima.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OpenRound {
    /// Su número.
    pub round: u32,
    /// La foto que había al componerlo.
    pub photo: TreeId,
    /// Cómo está.
    pub delivery: Delivery,
}

/// Un lote mandado.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SentRound {
    pub(crate) round: u32,
    /// La foto que había al componerlo, y no al mandarlo: es lo que el usuario había visto.
    pub(crate) photo: TreeId,
}

/// Un archivo que el usuario ha marcado como visto.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Seen {
    pub(crate) tree: TreeId,
    pub(crate) path: PathBuf,
}

/// Lo que le ha pasado al lote abierto.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Step {
    /// No se ha escrito nada en el terminal, o no se ha podido apuntar en el disco que se iba a
    /// mandar. Vuelven a ser borradores.
    NotWritten,
    /// Está en el cuadro del agente, sin mandar.
    Pasted,
    /// El agente se ha puesto a trabajar, y no puede ser por otra cosa: desde que se pegó no se ha
    /// tecleado nada, o solo un Intro.
    Working,
    /// No se puede asegurar: el agente no dice que trabaje, se ha tecleado algo más o ha acabado.
    Unsure,
    /// El usuario dice que lo ha mandado.
    UserSent,
    /// El usuario dice que lo ha borrado, o que no ha llegado. Vuelven a ser borradores.
    UserErased,
}

/// Por qué no se puede dar un paso. No cambia nada.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepError {
    /// Ese lote no es el que está abierto: ya se resolvió, o no existe.
    NotOpen {
        /// El lote.
        round: u32,
    },
    /// De como está no se pasa a eso.
    NotFrom {
        /// Cómo está.
        delivery: Delivery,
        /// Lo que se quería.
        step: Step,
    },
}

impl fmt::Display for StepError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotOpen { round } => write!(f, "la ronda {round} no está pendiente"),
            Self::NotFrom { .. } => f.write_str("de como está esa ronda no se puede pasar a eso"),
        }
    }
}

impl std::error::Error for StepError {}

/// Por qué no se puede poner, cambiar o quitar un comentario, o marcar un archivo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommentError {
    /// Está en blanco.
    Empty,
    /// Pasa de [`MAX_TEXT`].
    TooLong,
    /// Ese archivo no está en la comparación.
    NotShown,
    /// No hay líneas que comentar: el archivo no está en ese lado, no es de texto o no se ha leído;
    /// o esas no son unas líneas.
    NoLines,
    /// La ruta no es texto, y no se podría guardar ni escribírsela al agente.
    PathNotText,
    /// No hay ninguno con ese número.
    Unknown,
    /// Ya no es un borrador, o su lote no está resuelto.
    NotDraft,
}

impl fmt::Display for CommentError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Empty => "el comentario está en blanco",
            Self::TooLong => "el comentario es demasiado largo: no cabría en un lote",
            Self::NotShown => "ese archivo no está entre los que cambian",
            Self::NoLines => "ahí no hay ninguna línea que comentar",
            Self::PathNotText => "el nombre de ese archivo tiene algo que no es texto",
            Self::Unknown => "ese comentario ya no está",
            Self::NotDraft => "ese comentario ya va en un lote",
        })
    }
}

impl std::error::Error for CommentError {}

impl Review {
    /// Los comentarios, en el orden en el que se escribieron.
    pub fn comments(&self) -> &[Comment] {
        &self.0.comments
    }

    /// Cómo está uno de ellos.
    pub fn state(&self, comment: &Comment) -> CommentState {
        let Some(round) = comment.round else {
            return CommentState::Draft;
        };
        let open = self.0.open.as_ref().filter(|open| open.round == round);
        match open.map(|open| open.delivery) {
            None => CommentState::Sent { round },
            Some(Delivery::Sending) => CommentState::Sending { round },
            Some(Delivery::Pasted) => CommentState::Pasted { round },
            Some(Delivery::Unsure) => CommentState::Unsure { round },
        }
    }

    /// El lote que no está resuelto, si lo hay.
    pub fn open(&self) -> Option<&OpenRound> {
        self.0.open.as_ref()
    }

    /// La foto del último lote que se mandó. Lo que ha cambiado desde ella es lo que el agente ha
    /// hecho después de los comentarios.
    pub fn last_sent(&self) -> Option<&TreeId> {
        self.0.sent.as_ref().map(|sent| &sent.photo)
    }

    /// Pone un comentario en unas líneas de lo que se está enseñando. `path` es el
    /// [`FileChange::path`](crate::FileChange::path) del archivo, también para el lado de antes.
    ///
    /// Una línea de antes que sigue estando se apunta en el lado de ahora, que es donde el agente
    /// la puede encontrar.
    ///
    /// Que las líneas existan solo se comprueba si el parche las trae todas, que es en los archivos
    /// nuevos, los borrados y los que pasan a ser de otra clase. De los demás no se sabe cuántas
    /// tienen, y es cosa de quien llama.
    pub fn add(
        &mut self,
        shown: &ChangeSet,
        path: &Path,
        side: Side,
        lines: RangeInclusive<u32>,
        text: &str,
    ) -> Result<CommentId, CommentError> {
        check(text)?;
        let file = shown.file(path).ok_or(CommentError::NotShown)?;
        let path = match side {
            Side::After => file.path_after(),
            Side::Before => file.path_before(),
        };
        let path = path.ok_or(CommentError::NoLines)?;
        if !matches!(file.content, Content::Text(_)) || !is_range(&lines) {
            return Err(CommentError::NoLines);
        }
        let is_past = |[before, after]: [u32; 2]| match side {
            Side::Before => *lines.end() > before,
            Side::After => *lines.end() > after,
        };
        if file.last_lines().is_some_and(is_past) {
            return Err(CommentError::NoLines);
        }
        let spot = |tree: &TreeId, path: &Path, lines| Spot {
            tree: tree.clone(),
            path: path.to_owned(),
            lines,
        };
        let (origin, removed) = match side {
            Side::After => (spot(&shown.to, path, lines), None),
            Side::Before => {
                let trace = shown.trace(path, &lines);
                let count = file.removed_in(&lines);
                if count == 0 && trace.fate == Fate::Same {
                    (spot(&shown.to, &trace.path, trace.lines), None)
                } else {
                    let is_all = count == lines.end() - lines.start() + 1;
                    (spot(&shown.from, path, lines), Some(is_all))
                }
            }
        };
        if origin.path.to_str().is_none() {
            return Err(CommentError::PathNotText);
        }
        let place = match removed {
            Some(removed) => Place::Before { removed },
            None => Place::Now {
                at: origin.clone(),
                fate: Fate::Same,
            },
        };
        self.0.last_comment += 1;
        let id = CommentId(self.0.last_comment);
        self.0.comments.push(Comment {
            id,
            origin,
            place,
            text: text.to_owned(),
            round: None,
        });
        Ok(id)
    }

    /// Cambia el texto de un borrador. El de uno mandado es lo que se mandó, y no se toca.
    pub fn edit(&mut self, id: CommentId, text: &str) -> Result<(), CommentError> {
        check(text)?;
        let place = self.position(id)?;
        let comment = &mut self.0.comments[place];
        if comment.round.is_some() {
            return Err(CommentError::NotDraft);
        }
        text.clone_into(&mut comment.text);
        Ok(())
    }

    /// Quita un comentario, si es un borrador o ya está mandado. De un lote sin resolver no, porque
    /// puede tener que volver a ser un borrador.
    pub fn remove(&mut self, id: CommentId) -> Result<(), CommentError> {
        let place = self.position(id)?;
        let round = self.0.comments[place].round;
        if round.is_some() && round == self.0.open.as_ref().map(|open| open.round) {
            return Err(CommentError::NotDraft);
        }
        self.0.comments.remove(place);
        Ok(())
    }

    fn position(&self, id: CommentId) -> Result<usize, CommentError> {
        let place = self.0.comments.iter().position(|comment| comment.id == id);
        place.ok_or(CommentError::Unknown)
    }

    /// Marca un archivo como visto, o le quita la marca. Se quita sola si el archivo cambia.
    pub fn set_seen(
        &mut self,
        shown: &ChangeSet,
        path: &Path,
        seen: bool,
    ) -> Result<(), CommentError> {
        let file = shown.file(path).ok_or(CommentError::NotShown)?;
        if file.path.to_str().is_none() {
            return Err(CommentError::PathNotText);
        }
        self.0.seen.retain(|one| one.path != file.path);
        if seen {
            self.0.seen.push(Seen {
                tree: shown.to.clone(),
                path: file.path.clone(),
            });
        }
        Ok(())
    }

    /// Si el usuario ha marcado como visto ese archivo tal como está en `photo`.
    pub fn is_seen(&self, photo: &TreeId, path: &Path) -> bool {
        let mut seen = self.0.seen.iter();
        seen.any(|one| one.path == path && one.tree == *photo)
    }

    /// Desde qué fotos hay que seguir algo hasta `photo`, que es la nueva. Casi siempre es una, la
    /// anterior. Pueden ser más si un archivo se quedó fuera de alguna.
    pub fn behind(&self, photo: &TreeId) -> BTreeSet<TreeId> {
        let trees = self.current().filter(|tree| *tree != photo);
        trees.cloned().collect()
    }

    /// Las fotos que hacen falta todavía: para leer lo que se comentó, para seguirlo y para
    /// comparar con la última ronda. Las demás se pueden tirar.
    pub fn trees(&self) -> BTreeSet<TreeId> {
        let origins = self.0.comments.iter().map(|comment| &comment.origin.tree);
        let open = self.0.open.iter().map(|open| &open.photo);
        let trees = origins.chain(self.current()).chain(open);
        trees.chain(self.last_sent()).cloned().collect()
    }

    /// Las fotos en las que está lo que se sigue.
    fn current(&self) -> impl Iterator<Item = &TreeId> {
        let comments = self.0.comments.iter();
        let comments = comments.filter_map(|comment| match &comment.place {
            Place::Now { at, .. } => Some(&at.tree),
            Place::Before { .. } => None,
        });
        comments.chain(self.0.seen.iter().map(|seen| &seen.tree))
    }

    /// Lleva de una foto a la siguiente los comentarios que estén en `changes.from`, y quita las
    /// marcas de «visto» de los archivos que han cambiado.
    ///
    /// Un comentario marcado ya no deja de estarlo, aunque la línea vuelva a poner lo de antes. De
    /// un archivo que no ha entrado en la foto no se sabe nada, así que lo suyo se queda en la
    /// anterior hasta que entre.
    ///
    /// `changes` tiene que traer todos los archivos que cambian. Los que no se hayan leído
    /// ([`Content::Unread`]) se dan por cambiados.
    pub fn follow(&mut self, changes: &ChangeSet) {
        let is_moving =
            |tree: &TreeId, path: &Path| *tree == changes.from && !changes.is_left_out(path);
        for comment in &mut self.0.comments {
            let Place::Now { at, fate } = &mut comment.place else {
                continue;
            };
            if !is_moving(&at.tree, &at.path) {
                continue;
            }
            at.tree = changes.to.clone();
            if *fate == Fate::Gone {
                if let Some(file) = changes.file(&at.path) {
                    come_back(file, at, fate);
                }
                continue;
            }
            let trace = changes.trace(&at.path, &at.lines);
            if trace.path.to_str().is_none() {
                // Con ese nombre no se podría guardar. El que tenía, al menos, dice cuál era.
                *fate = Fate::Gone;
                continue;
            }
            at.path = trace.path;
            at.lines = trace.lines;
            *fate = (*fate).max(trace.fate);
        }
        self.0.seen.retain_mut(|seen| {
            if !is_moving(&seen.tree, &seen.path) {
                return true;
            }
            seen.tree = changes.to.clone();
            changes.file(&seen.path).is_none() && changes.file_before(&seen.path).is_none()
        });
    }

    /// La foto `lost` ya no se puede leer: lo que estaba en ella pasa a `photo` sin saber si ha
    /// cambiado. Los comentarios quedan marcados, y los archivos, sin ver.
    pub fn lose(&mut self, lost: &TreeId, photo: &TreeId) {
        for comment in &mut self.0.comments {
            if let Place::Now { at, fate } = &mut comment.place
                && at.tree == *lost
            {
                at.tree = photo.clone();
                *fate = Fate::Changed;
            }
        }
        self.0.seen.retain(|seen| seen.tree != *lost);
    }

    /// Apunta que se va a mandar ese lote. **Después se guarda en el disco, y solo entonces se
    /// escribe en el terminal**: si no se puede guardar, [`Step::NotWritten`].
    ///
    /// Si desde que se compuso ha cambiado algo de lo que lleva es un error, [`BatchError::Stale`].
    pub fn start(&mut self, batch: &ReviewBatch) -> Result<(), BatchError> {
        self.check_closed()?;
        if batch.stamp != self.stamp(batch.photo()) {
            return Err(BatchError::Stale);
        }
        let round = batch.round();
        for comment in &mut self.0.comments {
            comment.round.get_or_insert(round);
        }
        self.0.last_round = round;
        self.0.open = Some(OpenRound {
            round,
            photo: batch.photo().clone(),
            delivery: Delivery::Sending,
        });
        Ok(())
    }

    /// Lo que le ha pasado al lote abierto. Si ese paso no se puede dar es un error, y no cambia
    /// nada.
    ///
    /// | Está | Puede pasar a |
    /// |---|---|
    /// | Mandándose | Borrador, pegado, mandado o «no se sabe» |
    /// | Pegado | Mandado o «no se sabe»; y borrador, si lo dice el usuario |
    /// | «No se sabe» | Mandado, si el agente trabaja o lo dice el usuario; y borrador, si lo dice él |
    /// | Mandado, o borrador | A nada: ya no hay lote |
    pub fn step(&mut self, round: u32, step: Step) -> Result<(), StepError> {
        let open = self.0.open.as_mut().filter(|open| open.round == round);
        let open = open.ok_or(StepError::NotOpen { round })?;
        match (open.delivery, step) {
            (Delivery::Sending, Step::Pasted) => open.delivery = Delivery::Pasted,
            (Delivery::Sending | Delivery::Pasted, Step::Unsure) => {
                open.delivery = Delivery::Unsure;
            }
            (_, Step::Working) | (Delivery::Pasted | Delivery::Unsure, Step::UserSent) => {
                let photo = open.photo.clone();
                self.0.sent = Some(SentRound { round, photo });
                self.0.open = None;
            }
            (Delivery::Sending, Step::NotWritten)
            | (Delivery::Pasted | Delivery::Unsure, Step::UserErased) => {
                self.0.open = None;
                for comment in &mut self.0.comments {
                    comment.round = comment.round.filter(|one| *one != round);
                }
            }
            (delivery, step) => return Err(StepError::NotFrom { delivery, step }),
        }
        Ok(())
    }
}

impl From<Review> for Saved {
    fn from(review: Review) -> Self {
        review.0
    }
}

impl TryFrom<Saved> for Review {
    type Error = &'static str;

    fn try_from(saved: Saved) -> Result<Self, Self::Error> {
        if saved.is_sound() {
            Ok(Self(saved))
        } else {
            Err(Saved::WRONG)
        }
    }
}

impl Saved {
    /// Lo que se dice de uno que está bien escrito y no puede ser. No lleva nada suyo.
    pub(crate) const WRONG: &str = "lo que dice no puede ser";

    /// Si es algo que haya podido escribir la app. Lo demás de este crate cuenta con ello.
    fn is_sound(&self) -> bool {
        // Con números cerca del último no se podrían dar más.
        if self.last_comment > u64::MAX / 2 || self.last_round > u32::MAX / 2 {
            return false;
        }
        let sent = self.sent.as_ref().map_or(0, |sent| sent.round);
        let open = self.open.as_ref().map(|open| open.round);
        let last = open.unwrap_or(sent);
        let are_rounds_good = last <= self.last_round && open.is_none_or(|open| open > sent);
        let ids: BTreeSet<_> = self.comments.iter().map(|comment| comment.id).collect();
        let are_ids_good = ids.len() == self.comments.len()
            && ids.iter().all(|id| (1..=self.last_comment).contains(&id.0));
        let is_comment_good = |comment: &Comment| {
            let is_round_good = |round| Some(round) == open || (1..=sent).contains(&round);
            let is_place_good = match &comment.place {
                Place::Now { at, .. } => is_range(&at.lines),
                Place::Before { .. } => true,
            };
            is_range(&comment.origin.lines)
                && is_place_good
                && check(&comment.text).is_ok()
                && comment.round.is_none_or(is_round_good)
        };
        are_rounds_good && are_ids_good && self.comments.iter().all(is_comment_good)
    }
}

/// Si un texto vale como comentario.
fn check(text: &str) -> Result<(), CommentError> {
    if text.len() > MAX_TEXT {
        return Err(CommentError::TooLong);
    }
    // Uno hecho solo de lo que no se ve le llegaría vacío al agente.
    if clean(text).trim().is_empty() {
        return Err(CommentError::Empty);
    }
    Ok(())
}

/// Donde faltaba un archivo vuelve a haber uno, y no se sabe si es el mismo: el comentario se pone
/// donde estaba, o en la última línea si se sabe que ahora tiene menos.
fn come_back(file: &FileChange, at: &mut Spot, fate: &mut Fate) {
    *fate = Fate::Changed;
    if let Some([_, last]) = file.last_lines() {
        let last = last.max(1);
        at.lines = (*at.lines.start()).min(last)..=(*at.lines.end()).min(last);
    }
}

fn is_range(lines: &RangeInclusive<u32>) -> bool {
    *lines.start() > 0 && lines.start() <= lines.end()
}
