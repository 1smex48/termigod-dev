//! Qué palabras cambian entre una línea quitada y la que va en su sitio.

use std::ops::Range;

use similar::{Algorithm, DiffOp, capture_diff_slices};
use unicode_segmentation::UnicodeSegmentation as _;

use crate::Hunk;

#[cfg(test)]
mod tests;

/// Lo más largo que se compara palabra a palabra, en bytes. Dos líneas del todo distintas cuestan el
/// cuadrado de su largo, y en una de datos o en un archivo comprimido nadie mira palabras.
const MAX_LINE: usize = 500;

/// Cuántos bytes se comparan en un trozo como mucho: unas quinientas líneas de código cambiadas
/// seguidas, que ya es un archivo reescrito. Con los dos topes, el peor trozo tarda unas decenas de
/// milisegundos.
const MAX_HUNK: usize = 32 * 1024;

/// Qué parte de las letras de las dos líneas tiene que estar en ambas: una de cada tantas. Con menos,
/// son dos líneas distintas, y marcar las pocas palabras en las que coinciden solo estorba.
const MIN_COMMON: usize = 3;

/// Lo que cambia entre una línea quitada y la que va en su sitio.
///
/// Los trozos son bytes de su línea, leída como UTF-8 y con el carácter de sustitución donde no lo
/// sea, sin el salto ni el retorno de carro. Van en orden y no se tocan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WordChange {
    /// El número de la quitada.
    pub before: u32,
    /// El número de la nueva.
    pub after: u32,
    /// Lo que había y ya no está.
    pub removed: Vec<Range<usize>>,
    /// Lo que hay ahora en su lugar.
    pub added: Vec<Range<usize>>,
}

impl Hunk {
    /// Las líneas que se parecen a la que va en su sitio, con las palabras en las que se
    /// diferencian. La que va en el sitio de otra es la del mismo puesto dentro del cambio.
    ///
    /// No salen las que no se parecen, las que solo cambian en cómo acaban, ni las larguísimas.
    pub fn words(&self) -> Vec<WordChange> {
        let mut words = Vec::new();
        let mut compared = 0;
        for run in self.runs() {
            let pairs = run.removed.iter().zip(&run.added);
            for ((before, after), (old, new)) in
                run.lines_before().zip(run.lines_after()).zip(pairs)
            {
                let longest = old.text.len().max(new.text.len());
                if longest > MAX_LINE {
                    continue;
                }
                compared += old.text.len() + new.text.len();
                if compared > MAX_HUNK {
                    return words;
                }
                let [old, new] = [old, new].map(|line| String::from_utf8_lossy(&line.text));
                if let Some([removed, added]) = compare(&old, &new) {
                    words.push(WordChange {
                        before,
                        after,
                        removed,
                        added,
                    });
                }
            }
        }
        words
    }
}

fn compare(old: &str, new: &str) -> Option<[Vec<Range<usize>>; 2]> {
    let [old, new] = [old, new].map(|line| split(line.strip_suffix('\r').unwrap_or(line)));
    let mut changed = [Vec::new(), Vec::new()];
    let mut common = 0;
    for op in capture_diff_slices(Algorithm::Myers, &old, &new) {
        if let DiffOp::Equal { old_index, len, .. } = op {
            let same = old[old_index..old_index + len].iter();
            common += same.map(|word| weight(word)).sum::<usize>();
            continue;
        }
        for (changed, range) in changed.iter_mut().zip([op.old_range(), op.new_range()]) {
            changed.extend(range);
        }
    }
    let total: usize = old.iter().chain(&new).map(|word| weight(word)).sum();
    // Lo que coincide está en las dos, y en el total va dos veces.
    let is_alike = common * 2 * MIN_COMMON >= total;
    let is_changed = changed.iter().any(|words| !words.is_empty());
    let [removed, added] = changed;
    (is_alike && is_changed).then(|| [ranges(&old, &removed), ranges(&new, &added)])
}

/// Parte una línea en palabras, huecos y signos sueltos. Un nombre de código es una palabra, y
/// `uno.dos` son tres: con las reglas de Unicode sería una sola.
fn split(line: &str) -> Vec<&str> {
    #[derive(PartialEq)]
    enum Class {
        Word,
        Blank,
        Sign(usize),
    }
    // Por letras enteras, aunque estén hechas de varios caracteres.
    let letters: Vec<_> = line.grapheme_indices(true).collect();
    let class = |&(at, letter): &(usize, &str)| match letter.chars().next() {
        Some(first) if first.is_alphanumeric() || first == '_' => Class::Word,
        Some(first) if first.is_whitespace() => Class::Blank,
        _ => Class::Sign(at),
    };
    let words = letters.chunk_by(|a, b| class(a) == class(b));
    let words = words.filter_map(|word| {
        let (start, _) = word.first()?;
        let (last, letter) = word.last()?;
        line.get(*start..last + letter.len())
    });
    words.collect()
}

/// Lo que pesa una palabra al comparar: sus letras. Los huecos no cuentan.
fn weight(word: &str) -> usize {
    if word.trim().is_empty() {
        0
    } else {
        word.len()
    }
}

/// Dónde están esas palabras en la línea, con las seguidas juntas, y también las que solo separa
/// un hueco.
fn ranges(words: &[&str], changed: &[usize]) -> Vec<Range<usize>> {
    let starts = words.iter().scan(0, |end, word| {
        let start = *end;
        *end += word.len();
        Some(start)
    });
    let starts: Vec<_> = starts.collect();
    let is_next = |a: &usize, b: &usize| {
        let between = &words[a + 1..*b];
        between.iter().all(|word| word.trim().is_empty())
    };
    let groups = changed.chunk_by(is_next);
    let groups = groups.filter_map(|group| {
        let (first, last) = (*group.first()?, *group.last()?);
        Some(starts[first]..starts[last] + words[last].len())
    });
    groups.collect()
}
