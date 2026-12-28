//! El lote: los borradores, en el texto que se le manda al agente.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fmt;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::Path;

use crate::review::{Comment, CommentId, OpenRound, Place, Side};
use crate::text::{clean, cut, one_line};
use crate::{Delivery, Fate, Review, Spot, TreeId};

#[cfg(test)]
mod tests;

/// Lo más que puede ocupar un lote entero, en bytes: 16 KiB.
pub const MAX_BATCH: usize = 16 * 1024;

/// Cuántos comentarios caben en un lote.
pub const MAX_COMMENTS: usize = 100;

/// Lo que se enseña de una línea de código, en caracteres. El agente tiene el archivo.
const MAX_QUOTE: usize = 200;

/// Un lote compuesto: lo que se enseña en la vista previa, que es lo que se manda, letra a letra.
///
/// No se puede cambiar. Si cambia algo de lo que lleva hay que componer otro, y a
/// [`Review::start`] no le vale el de antes.
#[derive(Clone, PartialEq, Eq)]
pub struct ReviewBatch {
    round: u32,
    photo: TreeId,
    intro: String,
    body: String,
    /// La marca de los borradores con los que se compuso.
    pub(crate) stamp: u64,
}

/// Sin su texto, que es del usuario.
impl fmt::Debug for ReviewBatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let length = self.intro.len() + self.body.len();
        f.debug_struct("ReviewBatch")
            .field("round", &self.round)
            .field("photo", &self.photo)
            .field("text", &format_args!("{length} bytes"))
            .finish()
    }
}

impl ReviewBatch {
    /// Con lo que acaba cualquier lote, que nunca es un comentario: con algunos agentes, una `@` al
    /// final abre una lista en la que Intro elige en vez de mandar. Es también lo que se busca en la
    /// pantalla de uno que enseñe el texto tal cual, para saber que le ha llegado entero.
    pub const END: &str = "Fin de los comentarios.";

    /// Qué número tendrá su ronda.
    pub fn round(&self) -> u32 {
        self.round
    }

    /// La foto con la que se compuso.
    pub fn photo(&self) -> &TreeId {
        &self.photo
    }

    /// La primera frase, sola.
    pub fn intro(&self) -> &str {
        &self.intro
    }

    /// Los dos trozos en los que se escribe, en orden: la primera frase y lo demás. Van aparte
    /// porque algún agente marca lo que se le pega largo como traído de otro sitio, y la frase
    /// corta queda como escrita.
    pub fn parts(&self) -> [&str; 2] {
        [&self.intro, &self.body]
    }

    /// Todo seguido, que es lo que se enseña.
    pub fn text(&self) -> String {
        self.parts().concat()
    }

    /// Una marca de este lote. La interfaz la devuelve al mandarlo: si la del lote que sale entonces
    /// es otra, ha cambiado un comentario, la frase o la foto, y hay que enseñar el nuevo.
    ///
    /// Vale mientras la app esté abierta. No es para guardarla.
    pub fn fingerprint(&self) -> u64 {
        hash(&(self.stamp, &self.intro, &self.body))
    }

    /// La frase que se pone si el usuario no escribe otra.
    pub fn default_intro(comments: usize) -> String {
        if comments == 1 {
            return "He revisado tus cambios. Aplica este comentario y dime al final qué has hecho."
                .to_owned();
        }
        format!(
            "He revisado tus cambios. Aplica estos {comments} comentarios y dime al final qué has \
             hecho con cada uno."
        )
    }
}

/// Por qué no se puede componer o mandar un lote. Su texto es para enseñárselo a una persona.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BatchError {
    /// No hay ningún borrador.
    Nothing,
    /// Hay otro sin resolver. Iría encima, o se mandaría dos veces.
    Open {
        /// Qué ronda es.
        round: u32,
        /// Cómo está.
        delivery: Delivery,
    },
    /// Pasan de [`MAX_COMMENTS`]. No se parte solo.
    TooMany {
        /// Cuántos hay.
        count: usize,
    },
    /// Pasa de [`MAX_BATCH`]. No se parte solo.
    TooLong {
        /// Cuánto ocupa, en bytes.
        bytes: usize,
    },
    /// La primera frase tiene más de una línea.
    IntroLines,
    /// La primera frase no empieza por una letra, un número, «¿» o «¡». Otra cosa puede ser una
    /// orden: en Claude Code, un `!` en el cuadro vacío pasa a escribir órdenes del sistema.
    IntroStart,
    /// Desde que se compuso ha cambiado algo de lo que lleva.
    Stale,
}

impl fmt::Display for BatchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Nothing => f.write_str("no hay ningún comentario por mandar"),
            Self::Open { delivery, .. } => f.write_str(match delivery {
                Delivery::Sending => "ya se están mandando los comentarios",
                Delivery::Pasted => "los comentarios de antes están pegados, sin mandar",
                Delivery::Unsure => "no se sabe si han llegado los comentarios de antes",
            }),
            Self::TooMany { count } => write!(
                f,
                "son {count} comentarios, y en un lote caben {MAX_COMMENTS}: quita alguno"
            ),
            Self::TooLong { bytes } => write!(
                f,
                "los comentarios ocupan {} KiB, y en un lote caben {}: quita o acorta alguno",
                bytes.div_ceil(1024),
                MAX_BATCH / 1024
            ),
            Self::IntroLines => f.write_str("la primera frase tiene que ir en una sola línea"),
            Self::IntroStart => f.write_str(
                "la primera frase tiene que empezar por una letra, un número, «¿» o «¡»: con otra \
                 cosa, el agente la puede tomar por una orden",
            ),
            Self::Stale => f.write_str("los comentarios han cambiado desde que se enseñaron"),
        }
    }
}

impl std::error::Error for BatchError {}

impl Review {
    /// Compone el lote con todos los borradores.
    ///
    /// - `photo` es la última foto, a la que ya se han llevado los comentarios
    ///   ([`follow`](Self::follow)). De los que no estén en ella, porque su archivo se quedó fuera
    ///   o porque nadie los ha llevado, se dice que pueden haber cambiado.
    /// - `intro` es la primera frase. En blanco, la de serie.
    /// - `read` da lo que llevaba un archivo en una foto. De cada uno se pide una sola vez. Si da
    ///   `None`, sus comentarios van igual, sin citar ninguna línea.
    pub fn compose(
        &self,
        photo: &TreeId,
        intro: &str,
        read: impl FnMut(&TreeId, &Path) -> Option<Vec<u8>>,
    ) -> Result<ReviewBatch, BatchError> {
        self.check_closed()?;
        let mut drafts: Vec<_> = self
            .drafts()
            .map(|draft| (Shown::of(draft), draft))
            .collect();
        let count = drafts.len();
        if count == 0 {
            return Err(BatchError::Nothing);
        }
        if count > MAX_COMMENTS {
            return Err(BatchError::TooMany { count });
        }
        let intro = match clean(intro).trim() {
            "" => ReviewBatch::default_intro(count),
            intro if intro.contains('\n') => return Err(BatchError::IntroLines),
            intro if !intro.starts_with(starts_a_sentence) => return Err(BatchError::IntroStart),
            intro => intro.to_owned(),
        };
        drafts.sort_by(|(a, one), (b, other)| (a, one.id).cmp(&(b, other.id)));
        let quotes = self.quotes(read);
        let mut body = String::from("\n\n");
        for (number, (shown, draft)) in (1..).zip(&drafts) {
            body.push_str(&format!("{number}. {}\n", shown.sentence(draft, photo)));
            if let Some(line) = quotes.get(&draft.id) {
                body.push_str(&format!("> {line}\n"));
            }
            body.push_str(clean(&draft.text).trim());
            body.push_str("\n\n");
        }
        body.push_str(ReviewBatch::END);
        let bytes = intro.len() + body.len();
        if bytes > MAX_BATCH {
            return Err(BatchError::TooLong { bytes });
        }
        Ok(ReviewBatch {
            round: self.0.last_round + 1,
            photo: photo.clone(),
            intro,
            body,
            stamp: self.stamp(photo),
        })
    }

    /// La línea que se cita de cada borrador. Los archivos se leen de uno en uno, y no se guardan.
    fn quotes(
        &self,
        mut read: impl FnMut(&TreeId, &Path) -> Option<Vec<u8>>,
    ) -> BTreeMap<CommentId, String> {
        let mut files: BTreeMap<_, Vec<_>> = BTreeMap::new();
        for draft in self.drafts() {
            let file = (&draft.origin.tree, draft.origin.path.as_path());
            files.entry(file).or_default().push(draft);
        }
        let mut quotes = BTreeMap::new();
        for ((tree, path), drafts) in files {
            let Some(file) = read(tree, path) else {
                continue;
            };
            let found = drafts.into_iter();
            quotes.extend(found.filter_map(|draft| Some((draft.id, quote(&file, &draft.origin)?))));
        }
        quotes
    }

    /// Los que irían en el lote.
    fn drafts(&self) -> impl Iterator<Item = &Comment> {
        self.comments()
            .iter()
            .filter(|comment| comment.round.is_none())
    }

    /// Que no haya otro sin resolver.
    pub(crate) fn check_closed(&self) -> Result<(), BatchError> {
        match self.open() {
            None => Ok(()),
            Some(&OpenRound {
                round, delivery, ..
            }) => Err(BatchError::Open { round, delivery }),
        }
    }

    /// Una marca de todo lo que decide el lote, menos la primera frase.
    pub(crate) fn stamp(&self, photo: &TreeId) -> u64 {
        let drafts = self.drafts();
        let drafts = drafts.map(|draft| (draft.id, &draft.origin, &draft.place, &draft.text));
        hash(&(self.0.last_round, photo, drafts.collect::<Vec<_>>()))
    }
}

fn hash(value: &impl Hash) -> u64 {
    // El de la biblioteca, sin la semilla al azar: el mismo valor da siempre la misma marca.
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

/// Ninguna de estas es el principio de una orden para un agente.
fn starts_a_sentence(letter: char) -> bool {
    letter.is_alphanumeric() || matches!(letter, '¿' | '¡')
}

/// Dónde se dice que está un comentario. El orden es el del lote.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Shown {
    path: String,
    side: Side,
    first: u32,
    last: u32,
}

impl Shown {
    fn of(comment: &Comment) -> Self {
        let spot = match &comment.place {
            Place::Now { at, .. } => at,
            Place::Before { .. } => &comment.origin,
        };
        // Con la barra de git en todos los sistemas.
        let names = spot.path.components();
        let names = names.map(|name| name.as_os_str().to_string_lossy());
        Self {
            path: one_line(&names.collect::<Vec<_>>().join("/")),
            side: comment.side(),
            first: *spot.lines.start(),
            last: *spot.lines.end(),
        }
    }

    /// `src/menu.rs, líneas 42 a 45`, y lo que haya que decir de ellas. Tiene que ser verdad cuando
    /// se manda, y no solo cuando se escribió.
    fn sentence(&self, comment: &Comment, photo: &TreeId) -> String {
        let (are_many, path) = (self.first != self.last, &self.path);
        let lines = if are_many {
            format!("líneas {} a {}", self.first, self.last)
        } else {
            format!("línea {}", self.first)
        };
        let more = match &comment.place {
            Place::Now { fate, .. } => match (fate, are_many) {
                (Fate::Same, _) => "",
                // Puede no ser la misma, así que se dice solo lo que se sabe.
                (Fate::Moved, false) => ", igual que la que comenté en otro sitio",
                (Fate::Moved, true) => ", iguales que las que comenté en otro sitio",
                (Fate::Changed, false) => ", que ya no es como cuando la comenté",
                (Fate::Changed, true) => ", que ya no son como cuando las comenté",
                (Fate::Gone, _) => ", de un archivo que ya no está",
            },
            // Puede haber vuelto después: de ese lado no se sigue nada.
            Place::Before { removed: true } if are_many => {
                " de antes, que habías quitado cuando las comenté"
            }
            Place::Before { removed: true } => " de antes, que habías quitado cuando la comenté",
            Place::Before { removed: false } => " de antes",
        };
        let doubt = match &comment.place {
            Place::Now { at, .. } if at.tree != *photo && are_many => {
                "; pueden haber cambiado desde que las miré"
            }
            Place::Now { at, .. } if at.tree != *photo => {
                "; puede haber cambiado desde que la miré"
            }
            _ => "",
        };
        format!("{path}, {lines}{more}{doubt}")
    }
}

/// La primera línea de las comentadas que tenga algo, como estaba al escribir el comentario. Si no
/// ha cambiado es también la de ahora.
fn quote(file: &[u8], origin: &Spot) -> Option<String> {
    let mut lines = origin.lines_of(file).map(|line| one_line(&line));
    let line = lines.find(|line| !line.is_empty())?;
    Some(cut(&line, MAX_QUOTE))
}

impl Spot {
    /// Lo que ponen sus líneas, si `file` es lo que lleva el archivo en su foto. Para enseñar lo que
    /// se comentó cuando ya es otra cosa.
    pub fn text(&self, file: &[u8]) -> Vec<String> {
        self.lines_of(file).map(Cow::into_owned).collect()
    }

    fn lines_of<'a>(&self, file: &'a [u8]) -> impl Iterator<Item = Cow<'a, str>> {
        let first = self.lines.start().saturating_sub(1) as usize;
        let count = (self.lines.end() - self.lines.start().min(self.lines.end())) as usize + 1;
        let lines = file.split_inclusive(|&byte| byte == b'\n');
        let lines = lines.skip(first).take(count);
        lines.map(|line| {
            let line = line.strip_suffix(b"\n").unwrap_or(line);
            let line = line.strip_suffix(b"\r").unwrap_or(line);
            String::from_utf8_lossy(line)
        })
    }
}
