//! El resumen de lo que ve el núcleo en un momento.

use std::fmt;

use serde::{Deserialize, Serialize};
use tg_vt::{Cell, Color, Frame, FrameRow, TermEvent};

use super::mixer::Mixer;

/// De qué habla cada una de las cuentas de un resumen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Part {
    /// El tamaño y las celdas: su texto, sus colores, sus atributos y sus enlaces.
    Screen,
    /// Dónde está el cursor y qué forma tiene.
    Cursor,
    /// Los modos que tiene puestos el programa.
    Modes,
    /// El título.
    Title,
    /// La numeración de las líneas, que cambia si cambia cuánto historial hay.
    Lines,
    /// Los eventos, desde el principio.
    Events,
    /// Lo que se le ha contestado al programa, desde el principio.
    Replies,
}

impl Part {
    /// En el orden en el que van en el archivo.
    const ALL: [Self; 7] = [
        Self::Screen,
        Self::Cursor,
        Self::Modes,
        Self::Title,
        Self::Lines,
        Self::Events,
        Self::Replies,
    ];
}

impl fmt::Display for Part {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Screen => "la pantalla",
            Self::Cursor => "el cursor",
            Self::Modes => "los modos",
            Self::Title => "el título",
            Self::Lines => "la numeración de las líneas",
            Self::Events => "los eventos",
            Self::Replies => "las respuestas",
        })
    }
}

/// Una cuenta por cada [`Part`]. De ellas no se saca el texto de la sesión.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Summary([u64; Part::ALL.len()]);

impl Summary {
    /// `frame` tiene que estar completo.
    pub(crate) fn new(frame: &Frame, traffic: &Traffic) -> Self {
        // Con nombre, para que un campo nuevo no se quede fuera sin que nadie lo
        // decida.
        let Frame {
            size,
            full: _,
            rows,
            cursor,
            modes,
            sync_held,
            title,
            top_line,
            lines,
        } = frame;
        let of = |count: &dyn Fn(&mut Mixer)| {
            let mut mixer = Mixer::new();
            count(&mut mixer);
            mixer.value()
        };
        Self([
            of(&|mixer| {
                mixer.bytes(&json(size));
                rows.iter().for_each(|row| add_row(mixer, row));
            }),
            of(&|mixer| mixer.bytes(&json(cursor))),
            of(&|mixer| mixer.bytes(&json(&(modes, sync_held)))),
            of(&|mixer| mixer.bytes(title.as_bytes())),
            of(&|mixer| mixer.bytes(&json(&(top_line, lines)))),
            traffic.events.value(),
            traffic.replies.value(),
        ])
    }

    /// Lo que no es igual en los dos.
    pub(crate) fn differences(&self, other: &Self) -> Vec<Part> {
        let pairs = self.0.iter().zip(&other.0);
        let parts = Part::ALL.iter().zip(pairs);
        parts
            .filter(|(_, (one, other))| one != other)
            .map(|(part, _)| *part)
            .collect()
    }
}

/// Lo que ha salido del núcleo desde el principio, además de la pantalla.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Traffic {
    events: Mixer,
    replies: Mixer,
}

impl Traffic {
    pub(crate) const fn new() -> Self {
        Self {
            events: Mixer::new(),
            replies: Mixer::new(),
        }
    }

    /// Añade lo que ha salido de un `feed`.
    pub(crate) fn add(&mut self, events: &[TermEvent], replies: &[u8]) {
        for event in events {
            self.events.bytes(&json(event));
        }
        self.replies.bytes(replies);
    }
}

/// Los tipos que se resumen así son pequeños y no pueden fallar.
fn json(value: &impl Serialize) -> Vec<u8> {
    serde_json::to_vec(value).unwrap_or_default()
}

/// Las celdas van a mano, que son muchas.
fn add_row(mixer: &mut Mixer, row: &FrameRow) {
    let FrameRow {
        y,
        wrapped,
        cells,
        // Son tablas: cuenta lo que dice cada celda con ellas.
        graphemes: _,
        links: _,
    } = row;
    mixer.word(u64::from(*y) << 1 | u64::from(*wrapped));
    for cell in cells {
        let Cell {
            ch,
            grapheme,
            width,
            fg,
            bg,
            attrs,
            underline,
            underline_color,
            link,
        } = *cell;
        mixer.word(
            u64::from(ch)
                | u64::from(attrs.bits()) << 21
                | (width as u64) << 37
                | (underline as u64) << 40
                | u64::from(grapheme != 0) << 43
                | u64::from(link != 0) << 44,
        );
        mixer.word(color(fg) | color(bg) << 32);
        mixer.word(color(underline_color));
        for text in [row.grapheme_of(cell), row.link_of(cell)]
            .into_iter()
            .flatten()
        {
            mixer.bytes(text.as_bytes());
        }
    }
}

fn color(color: Color) -> u64 {
    match color {
        Color::Default => 0,
        Color::Indexed(index) => 1 << 24 | u64::from(index),
        Color::Rgb(r, g, b) => u64::from(u32::from_be_bytes([2, r, g, b])),
    }
}
