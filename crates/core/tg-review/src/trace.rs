//! A dónde han ido a parar unas líneas de una foto a otra.
//!
//! Lo dice el parche entre las dos: una línea que no sale en él sigue igual, un poco más arriba o
//! más abajo. Lo que hay que decidir es qué pasa con las que sí salen:
//!
//! - **Una línea sigue a otra solo si pone lo mismo**, letra a letra. Si no, lo que se comentaba es
//!   otra cosa, y se dice.
//! - **De varias, basta con que cambie una**, o con que se haya metido otra en medio.
//! - **Un trozo que se ha movido entero dentro de su archivo** sale quitado en un sitio y nuevo en
//!   otro. Se sigue si lo que coincide con lo de alrededor tiene bastantes letras y solo hay un
//!   sitio que se le parezca tanto, y **se dice** ([`Fate::Moved`]): una sentencia que se quita de
//!   una función y se escribe igual en otra se ve de la misma forma.
//! - **A otro archivo no se sigue**: una línea como un `use` se quita en uno y se pone en otro sin
//!   que tengan nada que ver.
//!
//! Entre dos líneas iguales, cuál sigue igual y cuál es nueva lo dice git, y aquí no se discute: si
//! se equivoca, no hay marca. Es lo mismo que enseña quien pinte el parche.

use std::iter;
use std::mem;
use std::ops::{Range, RangeInclusive};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use tg_git::DifferenceKind;

use crate::patch::{Content, Hunk, Line, Piece, Run};
use crate::{ChangeSet, FileChange};

#[cfg(test)]
mod tests;

/// Dónde están ahora unas líneas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trace {
    /// En qué archivo: el suyo, aunque haya cambiado de nombre.
    pub path: PathBuf,
    /// Qué líneas son. Si han cambiado, las que hay en su sitio, o la de encima si no hay nada:
    /// salvo en un archivo que se haya quedado vacío, siempre es una que está.
    pub lines: RangeInclusive<u32>,
    /// Si siguen siendo las mismas.
    pub fate: Fate,
}

/// Si unas líneas son las que eran. Van de menos a más: de varias fotos seguidas vale lo peor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fate {
    /// Las mismas, letra a letra, aunque tengan otro número.
    Same,
    /// Ponen lo mismo, letra a letra, y están en otro sitio del archivo: de donde estaban se han
    /// quitado. Casi siempre es que se han movido, pero pueden ser otras que se han escrito igual.
    Moved,
    /// Alguna ha cambiado, o no se sabe.
    Changed,
    /// El archivo ya no está.
    Gone,
}

/// Cuántas letras y números tiene que haber en lo que coincide para decir que un trozo se ha
/// movido. Son los que pide git para lo mismo, con `--color-moved`: menos los tiene cualquier `}`.
const MOVED_LETTERS: usize = 20;

/// Hasta dónde se mira alrededor, en líneas y hacia cada lado, y cuántos sitios. Solo se llega con
/// la misma línea repetida miles de veces, y ahí no se sabría cuál es.
const MOVED_AROUND: usize = 100;
const MOVED_PLACES: usize = 1000;

impl ChangeSet {
    /// Dónde están en [`to`](Self::to) unas líneas de [`from`](Self::from). `path` es la ruta que
    /// tenían entonces.
    pub fn trace(&self, path: &Path, lines: &RangeInclusive<u32>) -> Trace {
        let Some(file) = self.file_before(path) else {
            return Trace {
                path: path.to_owned(),
                lines: lines.clone(),
                fate: Fate::Same,
            };
        };
        let (lines, fate) = match &file.content {
            _ if file.kind == DifferenceKind::Deleted => (lines.clone(), Fate::Gone),
            // Lo que era un texto es ahora adónde lleva un enlace: es otra cosa aunque ponga lo mismo.
            Content::Text(hunks) if file.kind == DifferenceKind::Retyped => {
                (land(hunks, lines).0, Fate::Changed)
            }
            Content::Text(hunks) => land(hunks, lines),
            Content::Binary | Content::TooBig | Content::Unread => (lines.clone(), Fate::Changed),
        };
        Trace {
            path: file.path.clone(),
            lines,
            fate,
        }
    }
}

impl FileChange {
    /// Cuántas de esas líneas de antes se han quitado.
    pub(crate) fn removed_in(&self, lines: &RangeInclusive<u32>) -> u32 {
        let runs = self.hunks().iter().flat_map(Hunk::runs);
        let removed = runs.map(|run| {
            let run = run.lines_before();
            let end = run.end.min(lines.end().saturating_add(1));
            end.saturating_sub(run.start.max(*lines.start()))
        });
        removed.sum()
    }
}

/// Lo que se va sabiendo de unas líneas, de la primera a la última.
struct Landing {
    /// Las que ocupan ahora, ellas o lo que haya en su sitio.
    found: Option<(u32, u32)>,
    /// Si hasta aquí están todas, y seguidas.
    is_whole: bool,
    /// La de encima de la última que ha desaparecido sin nada en su lugar.
    above: u32,
}

impl Landing {
    fn put(&mut self, first: u32, last: u32) {
        let (low, high) = self.found.unwrap_or((first, first.saturating_sub(1)));
        self.is_whole &= high.checked_add(1) == Some(first);
        self.found = Some((low.min(first), high.max(last)));
    }
}

/// Dónde quedan unas líneas de un archivo que ha cambiado por dentro.
fn land(hunks: &[Hunk], lines: &RangeInclusive<u32>) -> (RangeInclusive<u32>, Fate) {
    let mut landing = Landing {
        found: None,
        is_whole: true,
        above: 1,
    };
    let mut home = None;
    let is_near = |piece: &Piece<'_>| piece.lines_before().start <= *lines.end();
    for piece in pieces(hunks).take_while(is_near) {
        let before = piece.lines_before();
        // Las que se buscan de entre las suyas, contadas desde la primera de ellas.
        let first = before.start.max(*lines.start()) - before.start;
        let end = before.end.min(lines.end().saturating_add(1)) - before.start;
        if first >= end {
            continue;
        }
        let run = match piece {
            Piece::Same { after, .. } => {
                landing.put(after.saturating_add(first), after.saturating_add(end - 1));
                continue;
            }
            Piece::Changed(run) => run,
        };
        for index in first as usize..end as usize {
            if let Some(same) = same_but_end(&run, index) {
                landing.put(same, same);
                continue;
            }
            if let Some(beside) = run.beside(index) {
                landing.put(beside, beside);
            }
            landing.is_whole = false;
            landing.above = (run.lines_after().end - 1).max(1);
        }
        if before.contains(lines.start()) && before.contains(lines.end()) {
            home = Some((run, first as usize..end as usize));
        }
    }
    if let (Some((first, last)), true) = (landing.found, landing.is_whole) {
        return (first..=last, Fate::Same);
    }
    if let Some(moved) = home.and_then(|(run, home)| moved(hunks, &run.removed, home)) {
        return (moved, Fate::Moved);
    }
    let (first, last) = landing.found.unwrap_or((landing.above, landing.above));
    (first..=last, Fate::Changed)
}

/// El archivo entero, a trozos: lo que sigue igual, también lo que no trae el parche, y lo que
/// cambia.
fn pieces(hunks: &[Hunk]) -> impl Iterator<Item = Piece<'_>> {
    let ends = |hunk: &Hunk| (hunk.before.end, hunk.after.end);
    let last = hunks.last().map_or((1, 1), ends);
    let mut previous = (1, 1);
    let inside = hunks.iter().flat_map(move |hunk| {
        let (before, after) = mem::replace(&mut previous, ends(hunk));
        let before = before..hunk.before.start;
        iter::once(Piece::Same { before, after }).chain(hunk.pieces())
    });
    let (before, after) = (last.0..u32::MAX, last.1);
    inside.chain([Piece::Same { before, after }])
}

/// Dónde está esa línea quitada, si lo único que ha cambiado es que ahora acaba en un salto, o que
/// ya no. Pasa con la última de un archivo, al añadirle otra detrás.
fn same_but_end(run: &Run<'_>, index: usize) -> Option<u32> {
    let line = run.removed[index];
    let is_same = |other: &&Line| other.text == line.text;
    let place = if line.ends {
        // La única nueva que puede no tener salto es la última: no hace falta mirarlas todas.
        let last = run.added.last().filter(|last| is_same(last));
        last.map(|_| run.added.len() - 1)
    } else {
        run.added.iter().position(is_same)
    };
    place.map(|place| run.lines_after().start + place as u32)
}

/// Dónde está ahora un trozo que se ha movido entero, o el único que pone lo mismo. `home` son las
/// líneas que se buscan, contadas entre las que se han quitado con ellas.
fn moved(hunks: &[Hunk], removed: &[&Line], home: Range<usize>) -> Option<RangeInclusive<u32>> {
    let sought = &removed[home.clone()];
    let is_same = |(a, b): &(&&Line, &&Line)| a.text == b.text;
    let mut best: Option<(usize, u32)> = None;
    let mut is_only = true;
    let mut places = 0;
    for run in hunks.iter().flat_map(Hunk::runs) {
        for (start, window) in run.added.windows(sought.len()).enumerate() {
            if !sought.iter().zip(window).all(|pair| is_same(&pair)) {
                continue;
            }
            places += 1;
            if places > MOVED_PLACES {
                return None;
            }
            let above = removed[..home.start].iter().rev();
            let above = above.zip(run.added[..start].iter().rev());
            let below = removed[home.end..].iter();
            let below = below.zip(&run.added[start + sought.len()..]);
            let around = above.take(MOVED_AROUND).take_while(is_same);
            let around = around.chain(below.take(MOVED_AROUND).take_while(is_same));
            let lines = window.iter().chain(around.map(|(line, _)| line));
            let score = lines.map(|line| letters(line)).sum();
            match best {
                Some((most, _)) if score < most => {}
                Some((most, _)) if score == most => is_only = false,
                _ => {
                    best = Some((score, run.lines_after().start + start as u32));
                    is_only = true;
                }
            }
        }
    }
    let (score, start) = best.filter(|_| is_only)?;
    let count = sought.len() as u32;
    (score >= MOVED_LETTERS).then(|| start..=start + count - 1)
}

/// Cuántas letras y números tiene. De lo que no es ASCII se cuenta cada byte.
fn letters(line: &Line) -> usize {
    let is_letter = |byte: &&u8| byte.is_ascii_alphanumeric() || !byte.is_ascii();
    line.text.iter().filter(is_letter).count()
}
