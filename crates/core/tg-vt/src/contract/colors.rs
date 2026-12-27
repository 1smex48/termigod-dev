//! Las comprobaciones de la quinta regla,
//! [`color_queries_use_default_colors`](super::color_queries_use_default_colors).

use super::{
    CURSOR_QUERY, Checker, ContractViolation, Viewer, difference, is_device_attributes, show,
};
use crate::{Palette, Rgb, SnapshotKind, TerminalBackend, TerminalColors};

/// BEL, uno de los dos finales de un OSC.
const BEL: &[u8] = b"\x07";

/// ST (`ESC \`), el otro.
const ST: &[u8] = b"\x1b\\";

/// Uno de los colores por los que puede preguntar un programa.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Slot {
    Foreground,
    Background,
    Cursor,
    Indexed(u8),
}

/// Los que se preguntan tras cada paso: el texto, el fondo, el cursor, tres
/// de los 16 colores de ANSI de la paleta y uno de los otros 240.
const WATCHED: [Slot; 7] = [
    Slot::Foreground,
    Slot::Background,
    Slot::Cursor,
    Slot::Indexed(1),
    Slot::Indexed(2),
    Slot::Indexed(3),
    Slot::Indexed(200),
];

/// Un color que pone el programa cuando ya había puesto otros. No está en
/// [`color_sets`] ni en [`changes`].
const ANOTHER: Rgb = Rgb::new(0x5a, 0x6b, 0x7c);

impl Slot {
    /// Lo que va en el OSC delante del color: `10`, o `4;1` en la paleta.
    fn code(self) -> String {
        match self {
            Self::Foreground => "10".to_owned(),
            Self::Background => "11".to_owned(),
            Self::Cursor => "12".to_owned(),
            Self::Indexed(index) => format!("4;{index}"),
        }
    }

    /// Cómo se llama en un mensaje.
    fn name(self) -> String {
        match self {
            Self::Foreground => "del color del texto".to_owned(),
            Self::Background => "del color del fondo".to_owned(),
            Self::Cursor => "del color del cursor".to_owned(),
            Self::Indexed(index) => format!("del índice {index} de la paleta"),
        }
    }

    /// El que le toca de `colors`.
    fn of(self, colors: &TerminalColors) -> Rgb {
        match self {
            Self::Foreground => colors.foreground,
            Self::Background => colors.background,
            Self::Cursor => colors.cursor,
            Self::Indexed(index) => colors.palette[index],
        }
    }

    /// La consulta, que acaba en `terminator`.
    fn query(self, terminator: &[u8]) -> Vec<u8> {
        osc(&format!("{};?", self.code()), terminator)
    }

    /// La respuesta a la consulta que acaba en `terminator`, si el color es
    /// `color`: 16 bits por canal, con cada byte repetido, y en minúsculas.
    fn reply(self, Rgb { r, g, b }: Rgb, terminator: &[u8]) -> Vec<u8> {
        osc(
            &format!(
                "{};rgb:{r:02x}{r:02x}/{g:02x}{g:02x}/{b:02x}{b:02x}",
                self.code()
            ),
            terminator,
        )
    }

    /// La secuencia con la que un programa lo cambia por `color`.
    fn change(self, color: Rgb, notation: Notation) -> Vec<u8> {
        osc(
            &format!("{};{}", self.code(), notation.write(color)),
            notation.terminator(),
        )
    }
}

/// `ESC ]`, `text` y el final.
fn osc(text: &str, terminator: &[u8]) -> Vec<u8> {
    [b"\x1b]", text.as_bytes(), terminator].concat()
}

/// Las dos formas de escribir un color que entiende todo backend.
#[derive(Debug, Clone, Copy)]
enum Notation {
    /// `#rrggbb`.
    Hash,
    /// `rgb:rr/gg/bb`.
    Slashes,
}

impl Notation {
    fn write(self, Rgb { r, g, b }: Rgb) -> String {
        match self {
            Self::Hash => format!("#{r:02x}{g:02x}{b:02x}"),
            Self::Slashes => format!("rgb:{r:02x}/{g:02x}/{b:02x}"),
        }
    }

    /// El final de los cambios que se escriben así. Cada forma va con uno,
    /// y así se prueban los dos.
    fn terminator(self) -> &'static [u8] {
        match self {
            Self::Hash => BEL,
            Self::Slashes => ST,
        }
    }
}

/// Los dos juegos de colores que se dan a los backends.
///
/// Cada color es distinto de los demás de su juego y de todos los del otro, y
/// casi todos tienen los tres canales distintos: un backend que confunde
/// índices, que cambia el orden de los canales, que no hace caso de los
/// colores o que se queda con los primeros contesta otra cosa.
fn color_sets() -> [TerminalColors; 2] {
    let palette =
        |color: fn(u8) -> Rgb| Palette::new(std::array::from_fn(|index| color(low_byte(index))));
    [
        TerminalColors {
            foreground: Rgb::new(0xa1, 0xa2, 0xa3),
            background: Rgb::new(0xb1, 0xb2, 0xb3),
            cursor: Rgb::new(0xc1, 0xc2, 0xc3),
            palette: palette(|index| Rgb::new(index, 0x11, 0x22)),
        },
        TerminalColors {
            foreground: Rgb::new(0xd1, 0xd2, 0xd3),
            background: Rgb::new(0xe1, 0xe2, 0xe3),
            cursor: Rgb::new(0xf1, 0xf2, 0xf3),
            palette: palette(|index| Rgb::new(0x33, index, 0x44)),
        },
    ]
}

/// Un índice de la paleta, que no pasa nunca de 255.
fn low_byte(index: usize) -> u8 {
    u8::try_from(index).unwrap_or(u8::MAX)
}

/// Los colores que pone el programa, uno por hueco. Ninguno está en
/// [`color_sets`].
type Changes = Vec<(Slot, Rgb)>;

/// Cambios para todos los de [`WATCHED`] menos el índice 3 de la paleta. Los
/// de cada forma de escribirlos son distintos.
fn changes(notation: Notation) -> Changes {
    let [foreground, background, cursor, one, two, high] = match notation {
        Notation::Hash => [
            Rgb::new(0x12, 0x34, 0x56),
            Rgb::new(0x65, 0x43, 0x21),
            Rgb::new(0x0a, 0x0b, 0x0c),
            Rgb::new(0xab, 0xcd, 0xef),
            Rgb::new(0x01, 0x02, 0x03),
            Rgb::new(0x0f, 0x2f, 0x4f),
        ],
        Notation::Slashes => [
            Rgb::new(0xfe, 0xdc, 0xba),
            Rgb::new(0x98, 0x76, 0x54),
            Rgb::new(0x90, 0xa0, 0xb0),
            Rgb::new(0x0d, 0x1d, 0x2d),
            Rgb::new(0x3c, 0x4c, 0x5c),
            Rgb::new(0x5d, 0x6d, 0x7d),
        ],
    };
    vec![
        (Slot::Foreground, foreground),
        (Slot::Background, background),
        (Slot::Cursor, cursor),
        (Slot::Indexed(1), one),
        (Slot::Indexed(2), two),
        (Slot::Indexed(200), high),
    ]
}

/// Los bytes con los que un programa hace esos cambios.
fn change_bytes(changes: &[(Slot, Rgb)], notation: Notation) -> Vec<u8> {
    changes
        .iter()
        .flat_map(|(slot, color)| slot.change(*color, notation))
        .collect()
}

/// Lo que tiene que contestar un backend: los últimos colores que se le
/// dieron y, por encima, los que cambió el programa.
#[derive(Clone, Copy)]
struct InEffect<'a> {
    given: &'a TerminalColors,
    program: &'a [(Slot, Rgb)],
}

impl InEffect<'_> {
    /// El color de `slot` y de dónde sale, para el mensaje.
    fn color(&self, slot: Slot) -> (Rgb, &'static str) {
        match self.program.iter().find(|(changed, _)| *changed == slot) {
            Some((_, color)) => (*color, "el que puso el programa"),
            None => (
                slot.of(self.given),
                "el último que se le dio con `set_default_colors`",
            ),
        }
    }
}

impl Checker<'_> {
    // --- Las consultas de color --------------------------------------------

    fn set_colors(
        &self,
        backend: &mut dyn TerminalBackend,
        colors: &TerminalColors,
        when: &str,
    ) -> Result<(), ContractViolation> {
        backend.set_default_colors(colors).map_err(|error| {
            self.violation(format!(
                "{when}, `set_default_colors` tiene que aceptar los colores del tema y falló: \
                 {error}"
            ))
        })
    }

    /// Un backend nuevo de 20x5 al que se le dio el primer juego de colores
    /// antes del primer `feed`, y cómo contarlo.
    fn backend_with_colors(
        &mut self,
        colors: &TerminalColors,
    ) -> Result<(Box<dyn TerminalBackend>, String), ContractViolation> {
        let mut backend = self.backend_of(20, 5)?;
        let when = "en un backend recién creado de 20x5, antes del primer `feed`";
        self.set_colors(backend.as_mut(), colors, when)?;
        Ok((
            backend,
            "en un backend recién creado de 20x5 con unos colores puestos con \
             `set_default_colors`"
                .to_owned(),
        ))
    }

    /// Un backend nuevo al que se le dieron el primer juego de colores,
    /// después los cambios del programa que dice `program` y, por último, el
    /// segundo juego; y cómo contarlo.
    fn backend_with_program_colors(
        &mut self,
        program: &[(Slot, Rgb)],
    ) -> Result<(Box<dyn TerminalBackend>, String), ContractViolation> {
        let [first, second] = color_sets();
        let (mut backend, when) = self.backend_with_colors(&first)?;
        let bytes = change_bytes(program, Notation::Hash);
        self.feed_without_reply(backend.as_mut(), &bytes, &when)?;
        let when = format!("{when}, tras un `feed` con {}", show(&bytes));
        self.set_colors(backend.as_mut(), &second, &when)?;
        Ok((
            backend,
            format!("{when} y otro `set_default_colors` con otros colores"),
        ))
    }

    /// Da `bytes`, que no llevan ninguna consulta: no tiene que salir ninguna
    /// respuesta.
    fn feed_without_reply(
        &self,
        backend: &mut dyn TerminalBackend,
        bytes: &[u8],
        when: &str,
    ) -> Result<(), ContractViolation> {
        let mut replies = Vec::new();
        self.feed(backend, bytes, &mut replies)?;
        self.expect_replies(
            &replies,
            b"",
            &format!(
                "{when}, un `feed` con {}, que no lleva ninguna consulta",
                show(bytes)
            ),
        )
    }

    /// Pregunta por el color de `slot` en un `feed` y mira la respuesta.
    fn expect_color(
        &self,
        backend: &mut dyn TerminalBackend,
        slot: Slot,
        terminator: &[u8],
        in_effect: InEffect<'_>,
        when: &str,
    ) -> Result<(), ContractViolation> {
        let query = slot.query(terminator);
        let mut replies = Vec::new();
        self.feed(backend, &query, &mut replies)?;
        let (color, origin) = in_effect.color(slot);
        self.expect_replies(
            &replies,
            &slot.reply(color, terminator),
            &format!(
                "{when}, un `feed` con {}, la consulta {}, tiene que contestar con {origin}, con \
                 16 bits por canal y acabando como la consulta",
                show(&query),
                slot.name()
            ),
        )
    }

    /// Pregunta por los colores de [`WATCHED`], uno por `feed`.
    fn expect_colors(
        &self,
        backend: &mut dyn TerminalBackend,
        in_effect: InEffect<'_>,
        when: &str,
    ) -> Result<(), ContractViolation> {
        for slot in WATCHED {
            self.expect_color(backend, slot, BEL, in_effect, when)?;
        }
        Ok(())
    }

    /// Pregunta por los 256 índices de la paleta en un solo `feed`, cada uno
    /// en su secuencia, y mira las 256 respuestas.
    fn expect_whole_palette(
        &self,
        backend: &mut dyn TerminalBackend,
        terminator: &[u8],
        given: &TerminalColors,
        when: &str,
    ) -> Result<(), ContractViolation> {
        let slots = || (0..=u8::MAX).map(Slot::Indexed);
        let queries: Vec<u8> = slots().flat_map(|slot| slot.query(terminator)).collect();
        let mut replies = Vec::new();
        self.feed(backend, &queries, &mut replies)?;
        let what = format!(
            "{when}, un solo `feed` con las 256 consultas de la paleta, de {} a {}, tiene que \
             dejar en `replies` sus 256 respuestas, en orden y cada una con el color que se le \
             dio",
            show(&Slot::Indexed(0).query(terminator)),
            show(&Slot::Indexed(u8::MAX).query(terminator)),
        );
        let mut rest = replies.as_slice();
        for slot in slots() {
            let expected = slot.reply(slot.of(given), terminator);
            let Some(after) = rest.strip_prefix(expected.as_slice()) else {
                let found = rest.get(..expected.len()).unwrap_or(rest);
                return self.fail(format!(
                    "{what}. En el puesto de la {} se esperaba {} y hay {}",
                    slot.name(),
                    show(&expected),
                    show(found)
                ));
            };
            rest = after;
        }
        self.expect_replies(
            rest,
            b"",
            &format!("{what}. Detrás de la última no va nada"),
        )
    }

    /// Comprobaciones 1 y 2.
    pub(super) fn colors_before_the_first_feed(&mut self) -> Result<(), ContractViolation> {
        let [given, _] = color_sets();
        let (mut backend, when) = self.backend_with_colors(&given)?;
        let in_effect = InEffect {
            given: &given,
            program: &[],
        };
        for terminator in [BEL, ST] {
            for slot in [Slot::Foreground, Slot::Background, Slot::Cursor] {
                self.expect_color(backend.as_mut(), slot, terminator, in_effect, &when)?;
            }
        }
        for terminator in [BEL, ST] {
            self.expect_whole_palette(backend.as_mut(), terminator, &given, &when)?;
        }
        Ok(())
    }

    /// Comprobación 3.
    pub(super) fn colors_change_while_running(&mut self) -> Result<(), ContractViolation> {
        let [first, second] = color_sets();
        let (backend, when) = self.backend_with_colors(&first)?;
        let mut viewer = Viewer::new(backend);
        let text: &[u8] = b"uno \x1b[31mdos";
        self.feed_without_reply(viewer.backend.as_mut(), text, &when)?;
        // El programa pide el aviso de cambio de tema: ni así lo escribe el
        // backend al recibir los colores. Lo que conteste al encender el
        // modo no lo fija el trait, y no se mira.
        let mode: &[u8] = b"\x1b[?2031h";
        self.feed(viewer.backend.as_mut(), mode, &mut Vec::new())?;
        let mut when = format!(
            "{when}, tras un `feed` con {} y otro con {}",
            show(text),
            show(mode)
        );
        let before = self
            .refresh(&mut viewer, SnapshotKind::Full, &when)?
            .clone();

        // El fotograma no cambia, ni sale nada por `replies`.
        when = format!("{when}, un `snapshot(Full)` y otro `set_default_colors` con otros colores");
        self.set_colors(viewer.backend.as_mut(), &second, &when)?;
        let after = self.refresh(&mut viewer, SnapshotKind::Full, &when)?;
        self.expect_same(
            &before,
            after,
            "el `snapshot(Full)` tiene que ser el mismo que antes de esa llamada, porque el \
             fotograma no lleva los colores resueltos",
            &when,
        )?;
        self.feed_without_reply(viewer.backend.as_mut(), b"x", &when)?;

        // Las consultas contestan ya con los nuevos.
        when = format!("{when}, y tras un `feed` con «x»");
        let in_effect = InEffect {
            given: &second,
            program: &[],
        };
        self.expect_colors(viewer.backend.as_mut(), in_effect, &when)?;
        self.expect_whole_palette(viewer.backend.as_mut(), BEL, &second, &when)?;

        // La «x» no se ha pedido todavía en ningún fotograma: otro cambio de
        // colores no la da por entregada.
        self.set_colors(viewer.backend.as_mut(), &first, &when)?;
        when = format!("{when}, sin pedir ningún fotograma, y otro `set_default_colors`");
        let summed = self
            .refresh(&mut viewer, SnapshotKind::SinceLast, &when)?
            .clone();
        let full = self.snapshot(viewer.backend.as_mut(), SnapshotKind::Full, &when)?;
        match difference(&full, &summed) {
            None => Ok(()),
            Some(difference) => self.fail(format!(
                "{when}, el fotograma de `snapshot(SinceLast)`, aplicado sobre el anterior, \
                 tiene que traer lo que cambió antes de la llamada, y no da lo mismo que el \
                 `snapshot(Full)` pedido justo después. {difference}"
            )),
        }
    }

    /// Comprobación 4, primera parte: la consulta, partida por cada uno de
    /// sus sitios.
    pub(super) fn split_color_query(&mut self) -> Result<(), ContractViolation> {
        let [given, _] = color_sets();
        let (mut backend, when) = self.backend_with_colors(&given)?;
        for slot in [Slot::Background, Slot::Indexed(1)] {
            for terminator in [BEL, ST] {
                let query = slot.query(terminator);
                let expected = slot.reply(slot.of(&given), terminator);
                for cut in 1..query.len() {
                    let (head, tail) = query.split_at(cut);
                    let when = format!(
                        "{when}, la consulta {} llegaba partida en dos `feed`, uno con {} y otro \
                         con {}",
                        slot.name(),
                        show(head),
                        show(tail)
                    );
                    let mut replies = Vec::new();
                    self.feed(backend.as_mut(), head, &mut replies)?;
                    // Con el ESC de `ESC \` un núcleo puede dar ya el OSC por
                    // acabado: lo que cuenta es que la respuesta esté, y una
                    // sola vez, al volver el segundo `feed`.
                    if cut <= query.len() - terminator.len() {
                        self.expect_replies(
                            &replies,
                            b"",
                            &format!("{when}, y con el primero la consulta no está entera"),
                        )?;
                    }
                    self.feed(backend.as_mut(), tail, &mut replies)?;
                    self.expect_replies(
                        &replies,
                        &expected,
                        &format!("{when}, y con el segundo tiene que salir la respuesta"),
                    )?;
                }
            }
        }
        Ok(())
    }

    /// Comprobación 4, segunda parte: los colores cambian con una consulta a
    /// medias.
    pub(super) fn colors_change_inside_a_query(&mut self) -> Result<(), ContractViolation> {
        let [first, second] = color_sets();
        let (mut backend, when) = self.backend_with_colors(&first)?;
        let slot = Slot::Background;
        let query = slot.query(BEL);
        for cut in 1..query.len() {
            // Los dos juegos se turnan: cada llamada cambia los colores.
            let given = if cut % 2 == 1 { &second } else { &first };
            let (head, tail) = query.split_at(cut);
            let mut replies = Vec::new();
            self.feed(backend.as_mut(), head, &mut replies)?;
            self.set_colors(
                backend.as_mut(),
                given,
                &format!("{when}, tras un `feed` con {}", show(head)),
            )?;
            self.feed(backend.as_mut(), tail, &mut replies)?;
            self.expect_replies(
                &replies,
                &slot.reply(slot.of(given), BEL),
                &format!(
                    "{when}, la consulta {} llegaba partida en dos `feed`, uno con {} y otro con \
                     {}, y entre los dos hubo otro `set_default_colors` con otros colores: tiene \
                     que salir la respuesta, con los últimos",
                    slot.name(),
                    show(head),
                    show(tail)
                ),
            )?;
        }
        Ok(())
    }

    /// Comprobación 5, primera parte: los cambios del programa.
    pub(super) fn colors_changed_by_the_program(&mut self) -> Result<(), ContractViolation> {
        let [first, second] = color_sets();
        let (mut backend, mut when) = self.backend_with_colors(&first)?;
        let mut program = Changes::new();
        for notation in [Notation::Hash, Notation::Slashes] {
            program = changes(notation);
            let bytes = change_bytes(&program, notation);
            self.feed_without_reply(backend.as_mut(), &bytes, &when)?;
            when = format!("{when}, tras un `feed` con {}", show(&bytes));
            let in_effect = InEffect {
                given: &first,
                program: &program,
            };
            self.expect_colors(backend.as_mut(), in_effect, &when)?;
        }

        // Otros colores por defecto no quitan los del programa.
        self.set_colors(backend.as_mut(), &second, &when)?;
        when = format!("{when} y otro `set_default_colors` con otros colores");
        let in_effect = InEffect {
            given: &second,
            program: &program,
        };
        self.expect_colors(backend.as_mut(), in_effect, &when)?;

        // Tampoco los que puso con el mismo valor que ya tenían: es lo que
        // hace uno que, al salir, escribe los que leyó al entrar.
        for (slot, color) in &mut program {
            *color = slot.of(&first);
        }
        let (mut backend, when) = self.backend_with_program_colors(&program)?;
        let in_effect = InEffect {
            given: &second,
            program: &program,
        };
        self.expect_colors(backend.as_mut(), in_effect, &when)
    }

    /// Comprobación 5, segunda parte: cada reinicio, en un backend nuevo con
    /// todos los cambios del programa puestos, devuelve lo suyo a los últimos
    /// colores, y nada más que lo suyo.
    pub(super) fn color_resets(&mut self) -> Result<(), ContractViolation> {
        let [_, second] = color_sets();
        let resets: [(&str, &[Slot]); 6] = [
            ("104;1", &[Slot::Indexed(1)]),
            ("104;1;200", &[Slot::Indexed(1), Slot::Indexed(200)]),
            (
                "104",
                &[Slot::Indexed(1), Slot::Indexed(2), Slot::Indexed(200)],
            ),
            ("110", &[Slot::Foreground]),
            ("111", &[Slot::Background]),
            ("112", &[Slot::Cursor]),
        ];
        for (reset, returned) in resets {
            for terminator in [BEL, ST] {
                let mut program = changes(Notation::Hash);
                let (mut backend, when) = self.backend_with_program_colors(&program)?;
                let bytes = osc(reset, terminator);
                self.feed_without_reply(backend.as_mut(), &bytes, &when)?;
                program.retain(|(slot, _)| !returned.contains(slot));
                let in_effect = InEffect {
                    given: &second,
                    program: &program,
                };
                let when = format!("{when}, y tras un `feed` con {}", show(&bytes));
                self.expect_colors(backend.as_mut(), in_effect, &when)?;
            }
        }
        Ok(())
    }

    /// Comprobación 5, tercera parte: un cambio y un reinicio, partidos por
    /// cada uno de sus sitios.
    pub(super) fn split_color_changes(&mut self) -> Result<(), ContractViolation> {
        let [given, _] = color_sets();
        let (mut backend, when) = self.backend_with_colors(&given)?;
        for (slot, reset) in [(Slot::Background, "111"), (Slot::Indexed(200), "104;200")] {
            for notation in [Notation::Hash, Notation::Slashes] {
                let change = slot.change(ANOTHER, notation);
                let reset = osc(reset, notation.terminator());
                let changed = [(slot, ANOTHER)];
                // Delante de cada uno va el otro, entero: el color solo sale
                // bien si el partido cuenta.
                for (what, split, before, program) in [
                    ("un cambio", &change, &reset, &changed[..]),
                    ("un reinicio", &reset, &change, &[]),
                ] {
                    for cut in 1..split.len() {
                        let (head, tail) = split.split_at(cut);
                        self.feed_without_reply(backend.as_mut(), before, &when)?;
                        let when = format!("{when}, tras un `feed` con {}", show(before));
                        self.feed_without_reply(backend.as_mut(), head, &when)?;
                        self.feed_without_reply(backend.as_mut(), tail, &when)?;
                        let in_effect = InEffect {
                            given: &given,
                            program,
                        };
                        let when = format!(
                            "{when}, y tras {what} de color partido en dos `feed`, uno con {} y \
                             otro con {}",
                            show(head),
                            show(tail)
                        );
                        self.expect_color(backend.as_mut(), slot, BEL, in_effect, &when)?;
                    }
                }
            }
        }
        Ok(())
    }

    /// Comprobación 5, cuarta parte: consulta, cambio y consulta del mismo
    /// color en un solo `feed`.
    pub(super) fn color_at_the_time_of_the_query(&mut self) -> Result<(), ContractViolation> {
        let [given, _] = color_sets();
        let (mut backend, when) = self.backend_with_colors(&given)?;
        for (slot, color) in changes(Notation::Hash) {
            let bytes = [
                slot.query(BEL),
                slot.change(color, Notation::Hash),
                slot.query(BEL),
            ]
            .concat();
            let mut replies = Vec::new();
            self.feed(backend.as_mut(), &bytes, &mut replies)?;
            self.expect_replies(
                &replies,
                &[slot.reply(slot.of(&given), BEL), slot.reply(color, BEL)].concat(),
                &format!(
                    "{when}, un solo `feed` con {}, que consulta el color, lo cambia y lo vuelve \
                     a consultar, tiene que dar dos respuestas, cada una con el color que había \
                     en el momento de su consulta",
                    show(&bytes)
                ),
            )?;
        }
        Ok(())
    }

    /// Comprobación 5, quinta parte: las consultas de color y las demás del
    /// mismo `feed` se contestan en el orden en que llegaron.
    pub(super) fn color_replies_in_order(&mut self) -> Result<(), ContractViolation> {
        let [given, _] = color_sets();
        let (mut backend, when) = self.backend_with_colors(&given)?;
        let (background, palette) = (Slot::Background, Slot::Indexed(1));
        let bytes = [
            CURSOR_QUERY,
            &background.query(BEL),
            b"\x1b[c",
            &palette.query(ST),
            CURSOR_QUERY,
        ]
        .concat();
        let cursor: &[u8] = b"\x1b[1;1R";
        let first = [cursor, &background.reply(background.of(&given), BEL)].concat();
        let last = [&palette.reply(palette.of(&given), ST), cursor].concat();
        let mut replies = Vec::new();
        self.feed(backend.as_mut(), &bytes, &mut replies)?;
        let middle = replies
            .strip_prefix(first.as_slice())
            .and_then(|rest| rest.strip_suffix(last.as_slice()));
        if middle.is_some_and(is_device_attributes) {
            return Ok(());
        }
        self.fail(format!(
            "{when}, un solo `feed` con {}, que mezcla consultas de color con otras, tiene que \
             contestarlas en el orden en que llegaron. Se esperaba en `replies` {}, una respuesta \
             de la forma `ESC [ ? … c` y {}, y hay {}",
            show(&bytes),
            show(&first),
            show(&last),
            show(&replies)
        ))
    }

    /// Comprobación 6: `ESC c`, dado en estos `feed`, devuelve los colores a
    /// los últimos que se dieron. Si el último lleva algo detrás, es un
    /// cambio del programa que se conserva: `kept`.
    fn colors_after(
        &mut self,
        chunks: &[&[u8]],
        kept: &[(Slot, Rgb)],
    ) -> Result<(), ContractViolation> {
        let [_, second] = color_sets();
        let (mut backend, mut when) = self.backend_with_program_colors(&changes(Notation::Hash))?;
        for chunk in chunks {
            self.feed_without_reply(backend.as_mut(), chunk, &when)?;
            when = format!("{when}, y tras un `feed` con {}", show(chunk));
        }
        let in_effect = InEffect {
            given: &second,
            program: kept,
        };
        self.expect_colors(backend.as_mut(), in_effect, &when)
    }

    /// Comprobación 6.
    pub(super) fn full_reset_restores_colors(&mut self) -> Result<(), ContractViolation> {
        self.colors_after(&[b"\x1bc"], &[])?;
        self.colors_after(&[b"\x1b", b"c"], &[])?;
        let kept = (Slot::Background, ANOTHER);
        let bytes = [b"\x1bc", kept.0.change(kept.1, Notation::Hash).as_slice()].concat();
        self.colors_after(&[&bytes], &[kept])?;

        // Las consultas de detrás de `ESC c`, en su mismo `feed`.
        let [_, second] = color_sets();
        let (mut backend, when) = self.backend_with_program_colors(&changes(Notation::Hash))?;
        let mut bytes = b"\x1bc".to_vec();
        let mut expected = Vec::new();
        for slot in WATCHED {
            bytes.extend(slot.query(BEL));
            expected.extend(slot.reply(slot.of(&second), BEL));
        }
        let mut replies = Vec::new();
        self.feed(backend.as_mut(), &bytes, &mut replies)?;
        self.expect_replies(
            &replies,
            &expected,
            &format!(
                "{when}, un solo `feed` con {}, que lleva `ESC c` y detrás unas consultas de \
                 color, tiene que contestarlas con los últimos colores que se le dieron con \
                 `set_default_colors`",
                show(&bytes)
            ),
        )
    }

    /// Comprobación 7.
    pub(super) fn colors_after_resize(&mut self) -> Result<(), ContractViolation> {
        let [given, _] = color_sets();
        let (mut backend, mut when) = self.backend_with_colors(&given)?;
        let mut program = changes(Notation::Slashes);
        program.retain(|(slot, _)| matches!(slot, Slot::Background | Slot::Indexed(2)));
        let bytes = change_bytes(&program, Notation::Slashes);
        self.feed_without_reply(backend.as_mut(), &bytes, &when)?;
        when = format!("{when}, tras un `feed` con {}", show(&bytes));

        let mut size = self.grid(20, 5)?;
        for (cols, rows) in [(30, 8), (10, 3)] {
            let new = self.grid(cols, rows)?;
            let change = format!("de {size} a {new}");
            self.resize(backend.as_mut(), new, &change)?;
            size = new;
            when = format!("{when}, y tras un `resize` {change}");
            let in_effect = InEffect {
                given: &given,
                program: &program,
            };
            self.expect_colors(backend.as_mut(), in_effect, &when)?;
        }

        let resets = [osc("111", BEL), osc("104", BEL)].concat();
        self.feed_without_reply(backend.as_mut(), &resets, &when)?;
        when = format!("{when}, y tras un `feed` con {}", show(&resets));
        let in_effect = InEffect {
            given: &given,
            program: &[],
        };
        self.expect_colors(backend.as_mut(), in_effect, &when)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    /// Las respuestas que se esperan son las que dio libghostty-vt 1.0.2 con
    /// estos mismos colores (nota 0007, M2), escritas a mano.
    #[test]
    fn las_respuestas_esperadas_son_las_medidas_en_la_nota_0007() {
        let [given, _] = color_sets();
        for (slot, terminator, expected) in [
            (
                Slot::Foreground,
                BEL,
                &b"\x1b]10;rgb:a1a1/a2a2/a3a3\x07"[..],
            ),
            (Slot::Background, BEL, b"\x1b]11;rgb:b1b1/b2b2/b3b3\x07"),
            (Slot::Cursor, ST, b"\x1b]12;rgb:c1c1/c2c2/c3c3\x1b\\"),
            (Slot::Indexed(1), BEL, b"\x1b]4;1;rgb:0101/1111/2222\x07"),
            (Slot::Indexed(16), ST, b"\x1b]4;16;rgb:1010/1111/2222\x1b\\"),
            (
                Slot::Indexed(255),
                BEL,
                b"\x1b]4;255;rgb:ffff/1111/2222\x07",
            ),
        ] {
            let reply = slot.reply(slot.of(&given), terminator);
            assert_eq!(show(&reply), show(expected));
        }
    }

    #[test]
    fn las_consultas_y_los_cambios_se_escriben_como_los_escribe_un_programa() {
        assert_eq!(Slot::Foreground.query(BEL), b"\x1b]10;?\x07");
        assert_eq!(Slot::Background.query(ST), b"\x1b]11;?\x1b\\");
        assert_eq!(Slot::Cursor.query(BEL), b"\x1b]12;?\x07");
        assert_eq!(Slot::Indexed(255).query(ST), b"\x1b]4;255;?\x1b\\");
        let color = Rgb::new(0x0a, 0xbc, 0x09);
        assert_eq!(
            Slot::Background.change(color, Notation::Hash),
            b"\x1b]11;#0abc09\x07"
        );
        assert_eq!(
            Slot::Indexed(7).change(color, Notation::Slashes),
            b"\x1b]4;7;rgb:0a/bc/09\x1b\\"
        );
    }

    /// Ningún color se repite, ni dentro de un juego, ni entre los dos, ni
    /// con los que pone el programa.
    #[test]
    fn los_colores_de_prueba_son_todos_distintos() {
        let mut all = Vec::new();
        for set in color_sets() {
            all.extend([set.foreground, set.background, set.cursor]);
            all.extend(set.palette.colors());
        }
        for notation in [Notation::Hash, Notation::Slashes] {
            all.extend(changes(notation).iter().map(|(_, color)| *color));
        }
        all.push(ANOTHER);
        assert_eq!(all.len(), 2 * 259 + 2 * 6 + 1);
        assert_eq!(all.iter().collect::<HashSet<_>>().len(), all.len());
    }
}
