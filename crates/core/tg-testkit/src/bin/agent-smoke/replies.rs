//! En qué se diferencian dos pantallas, sin nada de lo que ponen, y qué se puede decir
//! que cambia por lo que contesta el terminal.

use std::fmt;

use serde_json::Value;
use tg_types::GridSize;
use tg_vt::{Cell, Frame, FrameRow, ProgramState};

/// Lo que se compara de un arranque.
#[derive(Clone, Copy)]
pub struct Shown<'a> {
    pub screen: &'a Frame,
    /// Lo que contaba de su estado.
    pub state: Option<ProgramState>,
}

/// Una cosa que es distinta.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    what: What,
    /// Cuánto o cómo. Vacío si no hay más que decir.
    how: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum What {
    Size,
    /// Una fila, contando desde 1.
    Row(u16),
    /// Un modo, por su nombre en el fotograma.
    Mode(String),
    Cursor,
    Title,
    /// El estado que cuenta el programa.
    State,
}

impl fmt::Display for Change {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.what {
            What::Size => f.write_str("el tamaño")?,
            What::Row(row) => write!(f, "la fila {row}")?,
            What::Mode(mode) => write!(f, "el modo {mode}")?,
            What::Cursor => f.write_str("el cursor")?,
            What::Title => f.write_str("el título")?,
            What::State => f.write_str("el estado que cuenta con OSC 7501")?,
        }
        if self.how.is_empty() {
            Ok(())
        } else {
            write!(f, " ({})", self.how)
        }
    }
}

/// Unos cambios en una línea, o «nada».
pub fn listed(changes: &[Change]) -> String {
    if changes.is_empty() {
        return "nada".to_owned();
    }
    let changes: Vec<String> = changes.iter().map(ToString::to_string).collect();
    changes.join("; ")
}

/// Lo que cambia de un arranque a otro.
pub fn changes(before: Shown<'_>, after: Shown<'_>) -> Vec<Change> {
    let (old, new) = (before.screen, after.screen);
    let mut changes = Vec::new();
    let mut add = |what, how| changes.push(Change { what, how });
    if old.size != new.size {
        let shown = |size: GridSize| format!("{}x{}", size.cols(), size.rows());
        let how = format!("de {} a {}", shown(old.size), shown(new.size));
        add(What::Size, how);
    }
    for (old, new) in old.rows.iter().zip(&new.rows) {
        match different_cells(old, new) {
            0 => {}
            1 => add(What::Row(old.y + 1), "1 celda".to_owned()),
            cells => add(What::Row(old.y + 1), format!("{cells} celdas")),
        }
    }
    for (mode, old, new) in different_modes(old, new) {
        add(What::Mode(mode), format!("de {old} a {new}"));
    }
    for (differs, what) in [
        (old.cursor != new.cursor, What::Cursor),
        (old.title != new.title, What::Title),
        (before.state != after.state, What::State),
    ] {
        if differs {
            add(what, String::new());
        }
    }
    changes
}

/// Lo que cambia con cada respuesta distinta.
#[derive(Debug, PartialEq, Eq)]
pub struct Blamed {
    /// Lo que solo cambia en un arranque, en el orden en que llegaron.
    pub alone: Vec<Vec<Change>>,
    /// Lo que cambia en más de uno, y en cuántos. Puede ser de las respuestas, pero
    /// también algo que cambia al azar en cualquier arranque, como un consejo.
    pub shared: Vec<Change>,
}

/// Reparte lo que cambia en cada arranque con una respuesta distinta, `changed`. `noise`
/// es lo que cambia entre dos arranques iguales: de eso no se puede decir nada, y se
/// quita entero.
pub fn blame(changed: Vec<Vec<Change>>, noise: &[Change]) -> Blamed {
    let trials = changed.len();
    let with = |what: &What| {
        let has = |changes: &&Vec<Change>| changes.iter().any(|change| change.what == *what);
        changed.iter().filter(has).count()
    };
    let is_noise = |what: &What| noise.iter().any(|change| change.what == *what);
    let mut shared: Vec<Change> = Vec::new();
    for Change { what, .. } in changed.iter().flatten() {
        let count = with(what);
        let is_new = shared.iter().all(|change| change.what != *what);
        if count > 1 && is_new && !is_noise(what) {
            shared.push(Change {
                what: what.clone(),
                how: format!("en {count} de {trials}"),
            });
        }
    }
    let only_here = |change: &Change| with(&change.what) == 1 && !is_noise(&change.what);
    let alone = changed.iter().map(|changes| {
        let kept = changes.iter().filter(|change| only_here(change));
        kept.cloned().collect()
    });
    Blamed {
        alone: alone.collect(),
        shared,
    }
}

fn different_cells(old: &FrameRow, new: &FrameRow) -> usize {
    let pairs = old.cells.iter().zip(&new.cells);
    pairs
        .filter(|(before, after)| content(old, before) != content(new, after))
        .count()
}

/// Lo que se ve en una celda. Su grafema y su enlace son puestos en las tablas de su
/// fila, que en otra fila pueden ser otros.
fn content<'a>(row: &'a FrameRow, cell: &Cell) -> (Cell, Option<&'a str>, Option<&'a str>) {
    let plain = Cell {
        grapheme: 0,
        link: 0,
        ..*cell
    };
    (plain, row.grapheme_of(cell), row.link_of(cell))
}

/// Los modos se llaman como en el fotograma: así, uno nuevo se compara sin tocar esto.
fn different_modes(old: &Frame, new: &Frame) -> Vec<(String, String, String)> {
    let named = |frame: &Frame| match serde_json::to_value(frame.modes) {
        Ok(Value::Object(modes)) => modes,
        _ => serde_json::Map::new(),
    };
    let (old, new) = (named(old), named(new));
    old.into_iter()
        .filter_map(|(mode, old)| {
            let new = new.get(&mode)?;
            (old != *new).then(|| (mode, old.to_string(), new.to_string()))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use tg_vt::{Color, KittyKeyboardFlags};

    use super::*;
    use crate::screen::tests::screen;

    fn compared(old: &Frame, new: &Frame) -> Vec<Change> {
        let shown = |screen| Shown {
            screen,
            state: None,
        };
        changes(shown(old), shown(new))
    }

    #[test]
    fn dos_pantallas_iguales_no_se_diferencian_en_nada() {
        let one = screen(&[(1, "SECRETO")]);
        assert_eq!(listed(&compared(&one, &one)), "nada");
        // Las que se ven igual tampoco: el grafema está en otro puesto.
        let mut old = one.clone();
        old.rows[0].graphemes = vec!["e\u{301}".to_owned()];
        old.rows[0].cells[3].grapheme = 1;
        let mut new = old.clone();
        new.rows[0].graphemes.insert(0, "o\u{301}".to_owned());
        new.rows[0].cells[3].grapheme = 2;
        assert_eq!(listed(&compared(&old, &new)), "nada");
        new.rows[0].cells[3].grapheme = 1;
        assert_eq!(listed(&compared(&old, &new)), "la fila 1 (1 celda)");
    }

    #[test]
    fn cada_cosa_que_cambia_se_dice_sin_decir_que_pone() {
        let old = screen(&[(1, "SECRETO"), (3, "igual")]);
        let mut new = screen(&[(1, "SECRETA"), (3, "igual")]);
        new.rows[2].cells[0].fg = Color::Indexed(3);
        new.rows[2].cells[1].fg = Color::Indexed(3);
        new.cursor.x = 4;
        new.title = "SECRETO".to_owned();
        new.modes.kitty_keyboard = KittyKeyboardFlags::DISAMBIGUATE;
        new.modes.focus_events = true;
        let before = Shown {
            screen: &old,
            state: None,
        };
        let after = Shown {
            screen: &new,
            state: Some(ProgramState::Idle),
        };
        assert_eq!(
            listed(&changes(before, after)),
            "la fila 1 (1 celda); la fila 3 (2 celdas); el modo focus_events (de false a true); \
             el modo kitty_keyboard (de 0 a 1); el cursor; el título; el estado que cuenta con \
             OSC 7501"
        );
        let old = Frame::blank(GridSize::new(80, 24).unwrap());
        let new = Frame::blank(GridSize::new(100, 24).unwrap());
        let changes = listed(&compared(&old, &new));
        assert_eq!(changes, "el tamaño (de 80x24 a 100x24)");
    }

    /// Los nombres salen de `tg-vt`: si el fotograma dejara de escribirse como un
    /// objeto, no se compararía ninguno.
    #[test]
    fn se_comparan_todos_los_modos() {
        let modes = serde_json::to_value(Frame::blank(crate::visit::SIZE).modes).unwrap();
        assert!(modes.as_object().unwrap().len() > 5, "{modes}");
    }

    #[test]
    fn a_una_respuesta_se_le_achaca_solo_lo_que_no_cambia_de_otra_forma() {
        let row = |row, cells: u8| Change {
            what: What::Row(row),
            how: format!("{cells} celdas"),
        };
        let title = Change {
            what: What::Title,
            how: String::new(),
        };
        // La 6 cambia sola, aunque aquí solo se vea en una. La 37 no cambió entre los
        // dos de referencia, pero cambia en tres: puede ser un consejo.
        let noise = [row(6, 9)];
        let changed = vec![
            vec![row(6, 3), row(37, 27)],
            vec![row(37, 30)],
            vec![row(8, 2), row(37, 28), title.clone()],
            vec![],
        ];
        let blamed = blame(changed, &noise);
        let alone = [vec![], vec![], vec![row(8, 2), title], vec![]];
        assert_eq!(blamed.alone, alone);
        assert_eq!(listed(&blamed.shared), "la fila 37 (en 3 de 4)");
    }
}
