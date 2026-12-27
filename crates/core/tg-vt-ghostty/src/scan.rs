//! Un lector propio de los bytes que van a libghostty-vt, para lo que la
//! biblioteca no dice o no dice a tiempo.
//!
//! Sigue el analizador de DEC que describe vt100.net («A parser for DEC's
//! ANSI-compatible video terminals»), solo hasta donde hace falta, y guarda
//! su estado entre un `feed` y el siguiente, así que una secuencia partida
//! en varios `feed` se reconoce igual. Encuentra:
//!
//! - Los modos privados que el backend vigila (`CSI ? Pm h` y `CSI ? Pm l`),
//!   también entre otros modos (`CSI ? 9001 ; 1004 h`): 9001
//!   (win32-input-mode), que libghostty no conoce y que el backend lleva
//!   solo; 2026, para volver a retener tras un plazo vencido, porque la
//!   biblioteca cree que la retención sigue abierta y no vuelve a avisar;
//!   2027, para la red contra el fotograma atrasado, que necesita saber si el
//!   modo se apagó y se encendió dentro de un mismo `feed`; y los de la
//!   pantalla alternativa (47, 1047 y 1049), para numerar las líneas justo
//!   antes del cambio.
//! - El reinicio completo (RIS, `ESC c`), que apaga 9001; el reinicio suave
//!   (DECSTR, `CSI ! p`) y la restauración de modos (XTRESTORE,
//!   `CSI ? Pm r`), que pueden cambiar 2027.
//! - El final de cada OSC 133, la marca de prompt, para numerar su línea
//!   con la numeración al día.
//! - El borrado del historial (`CSI 3 J`) y lo que puede subir al historial
//!   hasta una pantalla entera con pocos bytes (ver [`Found::ScrollUp`]): la
//!   numeración se pone al día justo antes de cada uno.
//! - La repetición del último carácter (REP, `CSI n b`), con su `n`, para que
//!   el backend cuente las filas que puede bajar.
//! - Las secuencias que encienden el modo 40 (`CSI ? 40 h`), que deja al
//!   programa cambiar las columnas de la biblioteca con DECCOLM: el backend
//!   las cancela antes de su último byte.
//!
//! Apunta además, sin avisar de cada una, si el cursor guardado es uno que ya
//! se ha usado ([`Scanner::saved_cursor_is_spent`]).
//!
//! Los controles C1 de 8 bits, de 0x80 a 0x9F, valen lo que en libghostty
//! (medido en P10, y un test lo compara): en el texto no son controles,
//! porque lee UTF-8, ni tampoco en un OSC ni en el contenido de un DCS; en
//! medio de cualquier otra secuencia sí, y la acaban o empiezan otra. Algunos
//! además se ejecutan: 0x84 (IND) y 0x85 (NEL) bajan una fila. Aquí no se
//! buscan, porque solo importan para la numeración y los cuenta el backend al
//! partir la entrada en trozos, con el `ESC` que llevan delante (`piece_len`).
//! Un byte de 0xA0 en adelante no cambia de estado.

/// Los modos privados de DEC que el lector vigila.
pub(crate) const WIN32_INPUT: u16 = 9001;
pub(crate) const SYNC_OUTPUT: u16 = 2026;
pub(crate) const GRAPHEME_CLUSTER: u16 = 2027;
const ALT_SCREENS: [u16; 3] = [47, 1047, 1049];
const WATCHED: [u16; 6] = [WIN32_INPUT, SYNC_OUTPUT, GRAPHEME_CLUSTER, 47, 1047, 1049];

/// El modo que deja al programa cambiar él las columnas, a 132 o a 80, con
/// `CSI ? 3 h` y `CSI ? 3 l` (DECCOLM). Apagado de serie.
const ALLOW_COLUMNS: u16 = 40;

/// Guarda el cursor al encenderse y lo recupera al apagarse.
const SAVE_CURSOR: u16 = 1048;

/// La pantalla alternativa que guarda el cursor al entrar y lo recupera al
/// salir.
const ALT_SCREEN_SAVE_CURSOR: u16 = 1049;

/// El número de OSC de las marcas de prompt.
const OSC_PROMPT: u32 = 133;

/// Como en libghostty, una secuencia CSI con más parámetros que estos se
/// descarta.
const MAX_PARAMS: usize = 24;

/// Algo que el lector encontró.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Found {
    /// Un modo privado vigilado se encendió (`true`) o se apagó.
    DecMode { mode: u16, set: bool },
    /// Reinicio completo.
    FullReset,
    /// Reinicio suave.
    SoftReset,
    /// Restauración de modos vigilados (o de todos, sin parámetros).
    RestoreModes,
    /// Terminó una marca de prompt.
    PromptMark,
    /// `CSI 1 J`, que borra desde arriba hasta el cursor. A las filas que ya estaban en
    /// blanco les quita que sigan en la de abajo sin marcarlas como cambiadas (medido).
    EraseAbove,
    /// Borrado del historial: `CSI 3 J`, y también `CSI ? 3 J`, que en
    /// libghostty hace lo mismo (medido).
    ClearHistory,
    /// Algo que puede subir al historial hasta una pantalla entera, y no más
    /// (medido):
    ///
    /// - `CSI n S`, aunque `n` pase de las filas de la pantalla;
    /// - `CSI 22 J`, que sube lo que hay en la pantalla;
    /// - `CSI 2 J`, que también lo sube si lo último que hay en la pantalla es
    ///   un prompt marcado con OSC 133; aquí no se sabe, y cuenta siempre;
    /// - los dos anteriores con un `?` delante;
    /// - una secuencia APC, si pone una imagen de kitty y el cursor baja con
    ///   ella; aquí no se mira cuál es, y cuentan todas.
    ScrollUp,
    /// Repetición del último carácter (REP, `CSI n b`), `count` veces: de 1 a
    /// 65.535, que es lo más que repite libghostty aunque `n` sea mayor
    /// (medido).
    Repeat { count: u16 },
    /// Una secuencia que enciende el modo 40 (`CSI ? 40 h`, también entre
    /// otros modos). No tiene que llegar entera a la biblioteca: detrás van,
    /// con la misma posición, los demás modos que llevaba, cada uno en un
    /// [`Found::ResentMode`].
    AllowColumns,
    /// Un modo que encendía la secuencia de [`Found::AllowColumns`], se vigile
    /// o no: hay que mandárselo otra vez a la biblioteca.
    ResentMode { mode: u16 },
}

impl Found {
    /// Si cambia de pantalla, suelta filas o sube muchas al historial: la
    /// numeración se pone al día justo antes, para que sus referencias no se
    /// pierdan junto con otras filas que salgan por arriba en el mismo trozo.
    ///
    /// Con una repetición no siempre hace falta, y lo decide el backend, que
    /// sabe cuántas columnas hay.
    pub(crate) fn updates_numbering_before(self) -> bool {
        match self {
            Self::DecMode { mode, .. } => ALT_SCREENS.contains(&mode),
            // Los de una secuencia cancelada se mandan detrás de
            // `AllowColumns`, con la numeración ya al día.
            Self::FullReset
            | Self::RestoreModes
            | Self::ClearHistory
            | Self::ScrollUp
            | Self::AllowColumns => true,
            Self::SoftReset
            | Self::PromptMark
            | Self::EraseAbove
            | Self::Repeat { .. }
            | Self::ResentMode { .. } => false,
        }
    }
}

/// Lo encontrado en un trozo, con dónde acaba su secuencia dentro de ese
/// trozo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Hit {
    /// Posición siguiente al último byte de la secuencia.
    pub(crate) end: usize,
    pub(crate) found: Found,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Ground,
    Escape,
    EscapeIntermediate,
    CsiEntry,
    CsiParam,
    CsiIntermediate,
    CsiIgnore,
    Osc,
    /// El principio de un DCS, hasta la letra que dice cuál es.
    DcsHeader,
    /// El contenido de un DCS, o el de uno mal escrito.
    DcsText,
    /// APC: una cadena que acaba en ST, y que la biblioteca ejecuta entonces.
    Apc,
    /// SOS y PM: una cadena que acaba en ST y no hace nada.
    Text,
}

/// De quién es el cursor guardado de la pantalla principal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SavedCursor {
    /// De un programa, o no hay ninguno, o no se sabe.
    Program,
    /// Lo mismo, y se ve la alternativa, o puede que se vea: `CSI ? 1049 h`
    /// guarda entonces el de ella, y no toca este.
    Behind,
    /// Lo guardó `CSI ? 1049 h`, y todavía no se ha salido con
    /// `CSI ? 1049 l`: lo que se guarde ahora es de la alternativa, que tiene
    /// el suyo.
    AltScreen,
    /// Lo guardó `CSI ? 1049 h` y ya lo recuperó `CSI ? 1049 l`.
    Spent,
}

impl SavedCursor {
    /// Tras guardarlo un programa.
    fn saved(self) -> Self {
        match self {
            Self::AltScreen | Self::Behind => self,
            Self::Program | Self::Spent => Self::Program,
        }
    }

    /// Tras encender o apagar un modo, que puede guardarlo o recuperarlo.
    fn after_mode(self, mode: u16, set: bool) -> Self {
        match (mode, set, self) {
            (47 | 1047, true, Self::Program) => Self::Behind,
            (ALT_SCREEN_SAVE_CURSOR, true, Self::Behind) => Self::Behind,
            (47 | 1047 | ALT_SCREEN_SAVE_CURSOR, false, Self::Behind) => Self::Program,
            (ALT_SCREEN_SAVE_CURSOR, true, _) => Self::AltScreen,
            (ALT_SCREEN_SAVE_CURSOR, false, Self::AltScreen) => Self::Spent,
            (SAVE_CURSOR, true, _) => self.saved(),
            // Sale de la alternativa sin recuperarlo.
            (47 | 1047, false, Self::AltScreen) => Self::Program,
            _ => self,
        }
    }
}

/// El lector, con su estado.
#[derive(Debug, Clone)]
pub(crate) struct Scanner {
    state: State,
    private: Option<u8>,
    intermediate: Option<u8>,
    params: Vec<u32>,
    /// El último de `params` está vacío: lo último que se leyó es su
    /// separador.
    open_param: bool,
    /// Hay un `:` entre los parámetros, o alguno no cabe.
    malformed: bool,
    /// El número del OSC en curso, mientras se leen sus cifras.
    osc_number: u32,
    /// Ya se leyó el número del OSC: vino un `;` u otro byte.
    osc_number_done: bool,
    saved_cursor: SavedCursor,
    /// El último byte leído no es ASCII: puede haber un carácter a medias.
    maybe_split: bool,
}

impl Scanner {
    pub(crate) fn new() -> Self {
        Self {
            state: State::Ground,
            private: None,
            intermediate: None,
            params: Vec::new(),
            open_param: false,
            malformed: false,
            osc_number: 0,
            osc_number_done: false,
            saved_cursor: SavedCursor::Program,
            maybe_split: false,
        }
    }

    /// Si el cursor guardado es el que guardó `CSI ? 1049 h` y ya se recuperó
    /// con `CSI ? 1049 l`: ningún programa espera que siga ahí. `false` también
    /// mientras hay una secuencia o un carácter a medias, que es cuando no se
    /// puede dar nada más a la biblioteca sin romperlos.
    ///
    /// Uno guardado con `ESC 7` no cuenta aunque se haya recuperado: hay
    /// programas que lo guardan una vez y lo recuperan muchas.
    pub(crate) fn saved_cursor_is_spent(&self) -> bool {
        self.saved_cursor == SavedCursor::Spent && self.state == State::Ground && !self.maybe_split
    }

    /// Lee `bytes` y apunta en `hits` lo que encuentre, en orden.
    pub(crate) fn scan(&mut self, bytes: &[u8], hits: &mut Vec<Hit>) {
        for (index, &byte) in bytes.iter().enumerate() {
            self.step(index, byte, hits);
        }
        if let Some(last) = bytes.last() {
            self.maybe_split = !last.is_ascii();
        }
    }

    fn step(&mut self, index: usize, byte: u8, hits: &mut Vec<Hit>) {
        // Transiciones desde cualquier estado.
        match byte {
            0x1b => {
                if self.state == State::Osc {
                    self.end_osc(index + 1, hits);
                }
                self.end_apc(index + 1, hits);
                self.enter_escape();
                return;
            }
            0x18 | 0x1a => {
                self.state = State::Ground;
                return;
            }
            0x80..=0x9f if !matches!(self.state, State::Ground | State::Osc | State::DcsText) => {
                self.end_apc(index + 1, hits);
                self.c1(byte);
                return;
            }
            _ => {}
        }
        match self.state {
            State::Ground => {}
            State::Escape => self.escape(index, byte, hits),
            State::EscapeIntermediate => {
                if (0x30..=0x7e).contains(&byte) {
                    self.state = State::Ground;
                }
            }
            State::CsiEntry | State::CsiParam => self.csi_param(index, byte, hits),
            State::CsiIntermediate => match byte {
                0x20..=0x2f => {}
                0x30..=0x3f => self.state = State::CsiIgnore,
                0x40..=0x7e => self.csi_dispatch(index, byte, hits),
                _ => {}
            },
            State::CsiIgnore => {
                if (0x40..=0x7e).contains(&byte) {
                    self.state = State::Ground;
                }
            }
            State::Osc => self.osc(index, byte, hits),
            State::DcsHeader => self.dcs_header(byte),
            State::DcsText | State::Apc | State::Text => {}
        }
    }

    /// Un control C1 de 8 bits en medio de una secuencia: empieza la que le
    /// toca o, si no empieza ninguna, acaba la que había.
    fn c1(&mut self, byte: u8) {
        self.enter_escape();
        match byte {
            0x90 => self.state = State::DcsHeader,
            0x98 | 0x9e => self.state = State::Text,
            0x9f => self.state = State::Apc,
            0x9b => self.state = State::CsiEntry,
            0x9d => self.enter_osc(),
            _ => self.state = State::Ground,
        }
    }

    fn enter_osc(&mut self) {
        self.state = State::Osc;
        self.osc_number = 0;
        self.osc_number_done = false;
    }

    /// El principio de un DCS: un prefijo (`<`, `=`, `>` o `?`), parámetros,
    /// intermedios y la letra. Lo que no va en ese orden lo estropea.
    fn dcs_header(&mut self, byte: u8) {
        let first = self.params.is_empty();
        match byte {
            b'0'..=b'9' | b';' | 0x3c..=0x3f
                if self.intermediate.is_none() && (first || byte < 0x3c) =>
            {
                // Basta con saber que ya no es el primero.
                if first {
                    self.params.push(0);
                }
            }
            0x20..=0x2f => self.intermediate = Some(byte),
            0x30..=0x7e => self.state = State::DcsText,
            _ => {}
        }
    }

    fn enter_escape(&mut self) {
        self.state = State::Escape;
        self.private = None;
        self.intermediate = None;
        self.params.clear();
        self.open_param = false;
        self.malformed = false;
    }

    fn escape(&mut self, index: usize, byte: u8, hits: &mut Vec<Hit>) {
        match byte {
            b'[' => self.state = State::CsiEntry,
            b']' => self.enter_osc(),
            b'P' => self.state = State::DcsHeader,
            b'X' | b'^' => self.state = State::Text,
            b'_' => self.state = State::Apc,
            b'7' => {
                self.state = State::Ground;
                self.saved_cursor = self.saved_cursor.saved();
            }
            b'c' => {
                self.state = State::Ground;
                self.saved_cursor = SavedCursor::Program;
                self.hit(index + 1, Found::FullReset, hits);
            }
            0x20..=0x2f => self.state = State::EscapeIntermediate,
            0x30..=0x7e => self.state = State::Ground,
            // Los controles C0 se ejecutan sin salir de la secuencia, y lo
            // demás no la cambia.
            _ => {}
        }
    }

    fn csi_param(&mut self, index: usize, byte: u8, hits: &mut Vec<Hit>) {
        match byte {
            b'0'..=b'9' => {
                if self.params.is_empty() {
                    self.params.push(0);
                }
                if let Some(last) = self.params.last_mut() {
                    *last = last
                        .saturating_mul(10)
                        .saturating_add(u32::from(byte - b'0'));
                }
                self.open_param = false;
                self.state = State::CsiParam;
            }
            b';' | b':' => {
                if byte == b':' {
                    self.malformed = true;
                }
                if self.params.is_empty() {
                    self.params.push(0);
                }
                self.params.push(0);
                self.open_param = true;
                if self.params.len() > MAX_PARAMS {
                    self.state = State::CsiIgnore;
                    return;
                }
                self.state = State::CsiParam;
            }
            0x3c..=0x3f => {
                if self.state == State::CsiEntry {
                    self.private = Some(byte);
                    self.state = State::CsiParam;
                } else {
                    self.state = State::CsiIgnore;
                }
            }
            0x20..=0x2f => {
                self.intermediate = Some(byte);
                self.state = State::CsiIntermediate;
            }
            0x40..=0x7e => self.csi_dispatch(index, byte, hits),
            _ => {}
        }
    }

    fn csi_dispatch(&mut self, index: usize, final_byte: u8, hits: &mut Vec<Hit>) {
        self.state = State::Ground;
        let end = index + 1;
        match (self.private, self.intermediate, final_byte) {
            (Some(b'?'), None, b'h' | b'l') if !self.malformed => {
                let set = final_byte == b'h';
                // Un número que no cabe no es ningún modo de la biblioteca.
                let modes = self
                    .params
                    .iter()
                    .filter_map(|&param| u16::try_from(param).ok());
                for mode in modes.clone() {
                    self.saved_cursor = self.saved_cursor.after_mode(mode, set);
                }
                if set && modes.clone().any(|mode| mode == ALLOW_COLUMNS) {
                    self.hit(end, Found::AllowColumns, hits);
                    for mode in modes.filter(|mode| *mode != ALLOW_COLUMNS) {
                        self.hit(end, Found::ResentMode { mode }, hits);
                    }
                } else {
                    for mode in modes.filter(|mode| WATCHED.contains(mode)) {
                        self.hit(end, Found::DecMode { mode, set }, hits);
                    }
                }
            }
            (Some(b'?'), None, b'r') => {
                let watched = self.params.is_empty()
                    || self.params.iter().any(|&param| {
                        u16::try_from(param).is_ok_and(|mode| WATCHED.contains(&mode))
                    });
                if watched {
                    // Puede cambiar de pantalla, y aquí no se sabe a cuál.
                    self.saved_cursor = SavedCursor::Behind;
                    self.hit(end, Found::RestoreModes, hits);
                } else if self.params.contains(&u32::from(SAVE_CURSOR)) {
                    self.saved_cursor = self.saved_cursor.saved();
                }
            }
            (None, Some(b'!'), b'p') => {
                // Olvida el que haya: el de la salida no se puede usar.
                self.saved_cursor = self.saved_cursor.saved();
                self.hit(end, Found::SoftReset, hits);
            }
            (None | Some(b'?'), None, b'J') if !self.malformed => match self.only_param() {
                Some(2 | 22) => self.hit(end, Found::ScrollUp, hits),
                Some(1) => self.hit(end, Found::EraseAbove, hits),
                Some(3) => self.hit(end, Found::ClearHistory, hits),
                _ => {}
            },
            // Guarda el cursor o, con el modo 69, pone los márgenes: aquí no
            // se sabe, y no pasa nada por darlo siempre por guardado.
            (None, None, b's') => self.saved_cursor = self.saved_cursor.saved(),
            // Con cualquier parámetro: separarlo de lo que viene antes no
            // cambia lo que hace.
            (None, None, b'S') => self.hit(end, Found::ScrollUp, hits),
            (None, None, b'b') if !self.malformed => {
                if let Some(count) = self.only_param() {
                    let count = u16::try_from(count).unwrap_or(u16::MAX).max(1);
                    self.hit(end, Found::Repeat { count }, hits);
                }
            }
            _ => {}
        }
    }

    /// El parámetro de una secuencia que admite uno como mucho: 0 si no trae
    /// ninguno, y `None` si trae más. Como en la biblioteca, un `;` al final
    /// no añade otro: `CSI 22 ; J` es `CSI 22 J` (medido).
    fn only_param(&self) -> Option<u32> {
        match self.params.as_slice() {
            [] => Some(0),
            [only] => Some(*only),
            [only, _] if self.open_param => Some(*only),
            _ => None,
        }
    }

    fn osc(&mut self, index: usize, byte: u8, hits: &mut Vec<Hit>) {
        match byte {
            0x07 => {
                self.state = State::Ground;
                self.end_osc(index + 1, hits);
            }
            b'0'..=b'9' if !self.osc_number_done => {
                self.osc_number = self
                    .osc_number
                    .saturating_mul(10)
                    .saturating_add(u32::from(byte - b'0'));
            }
            _ => self.osc_number_done = true,
        }
    }

    /// Termina el OSC en curso, que acaba en `end` (tras su BEL o su ESC).
    fn end_osc(&mut self, end: usize, hits: &mut Vec<Hit>) {
        if self.osc_number == OSC_PROMPT {
            self.hit(end, Found::PromptMark, hits);
        }
        self.osc_number = 0;
        self.osc_number_done = false;
    }

    /// Termina el APC en curso, si hay uno, que acaba en `end`. Lo acaban un
    /// ESC y un C1, y la biblioteca lo ejecuta ahí; CAN y SUB lo cancelan
    /// (medido).
    fn end_apc(&self, end: usize, hits: &mut Vec<Hit>) {
        if self.state == State::Apc {
            self.hit(end, Found::ScrollUp, hits);
        }
    }

    fn hit(&self, end: usize, found: Found, hits: &mut Vec<Hit>) {
        hits.push(Hit { end, found });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ffi;
    use crate::handles::TerminalHandle;

    #[test]
    fn sabe_cuando_el_cursor_guardado_ya_se_ha_usado() {
        let spent = |bytes: &str| {
            let whole = {
                let mut scanner = Scanner::new();
                scanner.scan(bytes.as_bytes(), &mut Vec::new());
                scanner.saved_cursor_is_spent()
            };
            let mut scanner = Scanner::new();
            for byte in bytes.bytes() {
                scanner.scan(&[byte], &mut Vec::new());
            }
            assert_eq!(scanner.saved_cursor_is_spent(), whole, "{bytes:?}");
            whole
        };
        for bytes in [
            "\x1b[?1049h\x1b[?1049l",
            "\x1b[?1049h\x1b7dentro\x1b[?1049l",
            "\x1b7\x1b[?1049h\x1b[?1049l",
            "\x1b[?25;1049h\x1b[?1049;25l$ ",
            "\x1b[?1049h\x1b[?1049l\x1b8\x1b[u\x1b[?1048l\x1b[?1049l",
            // Al salir de la alternativa se vuelve al principio.
            "\x1b[?47h\x1b[?47l\x1b[?1049h\x1b[?1049l",
            "\x1b[?47h\x1b[?1049l\x1b[?1049h\x1b[?1049l",
        ] {
            assert!(spent(bytes), "{bytes:?}");
        }
        for bytes in [
            "",
            "$ ",
            "\x1b[?1049h",
            "\x1b[?1049h\x1b[?1049l\x1b[?1049h",
            "\x1b[?47h\x1b[?47l",
            // Sin haber entrado, no recupera el de la alternativa.
            "\x1b[?1049l",
            "\x1b7\x1b[?1049l",
            "\x1b[?1049h\x1b[?47l\x1b7\x1b[?1049l",
            // Dentro de la alternativa, 1049 guarda el de ella.
            "\x1b7\x1b[?47h\x1b[?1049h\x1b[?1049l",
            "\x1b7\x1b[?1047h\x1b[?1049h\x1b[?1049l\x1b[?1047l",
            "\x1b[?47h\x1b7\x1b[?1049h\x1b[?1049l",
            // Puede que se vea la alternativa.
            "\x1b[?47r\x1b[?1049h\x1b[?1049l",
        ] {
            assert!(!spent(bytes), "{bytes:?}");
        }
        for bytes in [
            "\x1b7",
            "\x1b[s",
            "\x1b[1;5s",
            "\x1b[?1048h",
            "\x1b[?1049r",
            "\x1b[?1048r",
            "\x1b[?25;1048r",
            "\x1b[!p",
            "\x1bc",
            // Con algo a medias, todavía no.
            "\x1b",
            "\x1b[3",
            "\x1b]0;x",
            "\x1bPq",
            "a\u{f1}",
        ] {
            let bytes = format!("\x1b[?1049h\x1b[?1049l{bytes}");
            assert!(!spent(&bytes), "{bytes:?}");
        }
    }

    fn scan_all(chunks: &[&[u8]]) -> Vec<Found> {
        let mut scanner = Scanner::new();
        let mut found = Vec::new();
        for chunk in chunks {
            let mut hits = Vec::new();
            scanner.scan(chunk, &mut hits);
            found.extend(hits.iter().map(|hit| hit.found));
        }
        found
    }

    fn dec(mode: u16, set: bool) -> Found {
        Found::DecMode { mode, set }
    }

    #[test]
    fn encuentra_9001_solo_entre_otros_modos_y_al_apagarse() {
        assert_eq!(scan_all(&[b"\x1b[?9001h"]), [dec(9001, true)]);
        assert_eq!(scan_all(&[b"\x1b[?9001;1004h"]), [dec(9001, true)]);
        assert_eq!(scan_all(&[b"\x1b[?1004;9001l"]), [dec(9001, false)]);
        assert_eq!(
            scan_all(&[b"\x1b[?2026;2027;9001h"]),
            [dec(2026, true), dec(2027, true), dec(9001, true)]
        );
    }

    #[test]
    fn una_secuencia_partida_en_varios_trozos_se_encuentra_igual() {
        let whole: &[u8] = b"ab\x1b[?9001h\x1b[?2027lcd";
        let expected = scan_all(&[whole]);
        for cut in 0..=whole.len() {
            let (first, second) = whole.split_at(cut);
            assert_eq!(scan_all(&[first, second]), expected, "corte en {cut}");
        }
        let bytes: Vec<&[u8]> = whole.chunks(1).collect();
        assert_eq!(scan_all(&bytes), expected);
    }

    #[test]
    fn el_reinicio_y_los_demas_cambios_de_modo() {
        assert_eq!(scan_all(&[b"\x1bc"]), [Found::FullReset]);
        assert_eq!(scan_all(&[b"\x1b[3J"]), [Found::ClearHistory]);
        for clear in [&b"\x1b[?3J"[..], b"\x1b[3;J", b"\x1b[03J", b"\x1b[?3;J"] {
            assert_eq!(scan_all(&[clear]), [Found::ClearHistory]);
        }
        for above in [&b"\x1b[1J"[..], b"\x1b[?1J", b"\x1b[1;J"] {
            assert_eq!(scan_all(&[above]), [Found::EraseAbove]);
        }
        for ignored in [
            &b"\x1b[J"[..],
            b"\x1b[3;1J",
            b"\x1b[;3J",
            b"\x1b[3;;J",
            b"\x1b[3:J",
            b"\x1b[>3J",
            b"\x1b[3 J",
        ] {
            assert!(
                scan_all(&[ignored]).is_empty(),
                "{}",
                ignored.escape_ascii()
            );
        }
        assert_eq!(scan_all(&[b"\x1b[!p"]), [Found::SoftReset]);
        assert_eq!(scan_all(&[b"\x1b[?2027r"]), [Found::RestoreModes]);
        assert_eq!(scan_all(&[b"\x1b[?r"]), [Found::RestoreModes]);
        assert!(scan_all(&[b"\x1b[?1r"]).is_empty());
        assert_eq!(
            scan_all(&[b"\x1b[S", b"\x1b[50S"]),
            [Found::ScrollUp, Found::ScrollUp]
        );
        assert!(Found::ScrollUp.updates_numbering_before());
        // Ni XTSMGRAPHICS (`CSI ? Pi ; Pa ; Pv S`) ni `CSI n SP S` son
        // desplazamientos hacia arriba.
        assert!(scan_all(&[b"\x1b[?1;1S", b"\x1b[5 S"]).is_empty());
    }

    #[test]
    fn lo_que_puede_subir_una_pantalla_va_aparte() {
        for seen in [
            &b"\x1b[22J"[..],
            b"\x1b[2J",
            b"\x1b[?22J",
            b"\x1b[?2J",
            b"\x1b[22;J",
            b"\x1b[022J",
            b"\x9b\x1b[2J",
        ] {
            assert_eq!(
                scan_all(&[seen]),
                [Found::ScrollUp],
                "{}",
                seen.escape_ascii()
            );
        }
        for ignored in [&b"\x1b[22;1J"[..], b"\x1b[;22J", b"\x1b[>22J", b"\x1b[222J"] {
            assert!(
                scan_all(&[ignored]).is_empty(),
                "{}",
                ignored.escape_ascii()
            );
        }
    }

    #[test]
    fn una_apc_cuenta_donde_la_biblioteca_la_ejecuta() {
        let hits = |bytes: &[u8]| {
            let mut hits = Vec::new();
            Scanner::new().scan(bytes, &mut hits);
            hits.iter()
                .map(|hit| (hit.end, hit.found))
                .collect::<Vec<_>>()
        };
        // Al ver el `ESC` de su final, aunque después no venga la barra, o un
        // C1; y también si la abre un C1.
        assert_eq!(hits(b"\x1b_Ga\x1b\\"), [(5, Found::ScrollUp)]);
        assert_eq!(hits(b"\x1b_Ga\x1bc")[0], (5, Found::ScrollUp));
        assert_eq!(hits(b"\x1b_Ga\x9c"), [(5, Found::ScrollUp)]);
        assert_eq!(hits(b"\x1b[\x9fGa\x9c"), [(6, Found::ScrollUp)]);
        // CAN y SUB la cancelan, BEL no la acaba, y SOS y PM no hacen nada.
        for ignored in [
            &b"\x1b_Ga\x18"[..],
            b"\x1b_Ga\x1a",
            b"\x1b_Ga\x07",
            b"\x1b_Ga\x18\x1b\\",
            b"\x1bXGa\x1b\\",
            b"\x1b^Ga\x1b\\",
        ] {
            assert_eq!(hits(ignored), [], "{}", ignored.escape_ascii());
        }
    }

    #[test]
    fn una_repeticion_dice_cuantas_veces() {
        for (bytes, count) in [
            (&b"\x1b[b"[..], 1),
            (b"\x1b[0b", 1),
            (b"\x1b[;b", 1),
            (b"\x1b[1b", 1),
            (b"\x1b[79b", 79),
            (b"\x1b[79;b", 79),
            (b"\x1b[65535b", u16::MAX),
            (b"\x1b[65536b", u16::MAX),
            (b"\x1b[99999999999999b", u16::MAX),
        ] {
            assert_eq!(
                scan_all(&[bytes]),
                [Found::Repeat { count }],
                "{}",
                bytes.escape_ascii()
            );
        }
        for ignored in [
            &b"\x1b[3;1b"[..],
            b"\x1b[;3b",
            b"\x1b[?3b",
            b"\x1b[3:b",
            b"\x1b[3 b",
        ] {
            assert!(
                scan_all(&[ignored]).is_empty(),
                "{}",
                ignored.escape_ascii()
            );
        }
        // Las columnas las sabe el backend: es quien decide si va aparte.
        assert!(!Found::Repeat { count: u16::MAX }.updates_numbering_before());
    }

    #[test]
    fn lo_que_no_es_un_modo_privado_vigilado_no_cuenta() {
        for bytes in [
            &b"\x1b[9001h"[..],
            b"\x1b[>9001h",
            b"\x1b[?9001$p",
            b"\x1b[?9001:1h",
            b"\x1b[?1h",
            b"\x9b?9001h",
            b"\x1b]0;\x1b[?9001h",
            b"\x1bP\x1b[?2026h",
        ] {
            let found = scan_all(&[bytes]);
            // Dentro de un OSC o de un DCS, el ESC acaba la cadena y lo que
            // sigue es una secuencia nueva: esos dos sí cuentan.
            if bytes.starts_with(b"\x1b]") || bytes.starts_with(b"\x1bP") {
                assert_eq!(found.len(), 1, "{bytes:?}");
            } else {
                assert!(found.is_empty(), "{bytes:?}: {found:?}");
            }
        }
    }

    #[test]
    fn cancelar_una_secuencia_la_descarta() {
        assert!(scan_all(&[b"\x1b[?90\x1801h"]).is_empty());
        assert!(scan_all(&[b"\x1b[?90\x1a01h"]).is_empty());
    }

    #[test]
    fn el_final_de_un_osc_133_con_bel_o_con_st() {
        assert_eq!(scan_all(&[b"\x1b]133;A\x07"]), [Found::PromptMark]);
        // Abierta por un C1 dentro de otra secuencia.
        assert_eq!(scan_all(&[b"\x1b[\x9d133;A\x07"]), [Found::PromptMark]);
        assert_eq!(scan_all(&[b"\x1b]133;D;0\x1b\\"]), [Found::PromptMark]);
        assert!(scan_all(&[b"\x1b]1330;A\x07"]).is_empty());
        assert!(scan_all(&[b"\x1b]0;133\x07"]).is_empty());
        // El número de uno cancelado no pasa al siguiente.
        assert!(scan_all(&[b"\x1b]133;A\x18\x1b]0;t\x07"]).is_empty());
        assert_eq!(
            scan_all(&[b"\x1b]0;t\x18\x1b]133;A\x07"]),
            [Found::PromptMark]
        );
        assert!(scan_all(&[b"\x1b]13\x18\x1b]3;A\x07"]).is_empty());
    }

    #[test]
    fn cada_hallazgo_dice_donde_acaba_su_secuencia() {
        let mut scanner = Scanner::new();
        let mut hits = Vec::new();
        scanner.scan(b"ab\x1b[?1049hcd", &mut hits);
        assert_eq!(
            hits,
            [Hit {
                end: 10,
                found: dec(1049, true)
            }]
        );
        assert!(hits.iter().all(|hit| hit.found.updates_numbering_before()));

        // Si empezó en un trozo anterior, acaba en este.
        let mut hits = Vec::new();
        scanner.scan(b"\x1b[?10", &mut hits);
        assert!(hits.is_empty());
        scanner.scan(b"49lx", &mut hits);
        assert_eq!(
            hits,
            [Hit {
                end: 3,
                found: dec(1049, false)
            }]
        );
    }

    /// Encender el modo 40 sale antes que nada, y los demás modos de su
    /// secuencia, detrás y en orden, para mandarlos otra vez. Apagarlo, o
    /// cualquier otra secuencia que lleve un 40, no cuenta.
    #[test]
    fn el_modo_40_cancela_su_secuencia_y_los_demas_se_mandan_otra_vez() {
        let resent = |mode| Found::ResentMode { mode };
        assert_eq!(scan_all(&[b"\x1b[?40h"]), [Found::AllowColumns]);
        assert_eq!(
            scan_all(&[b"\x1b[?1049;40;3;40;9001h"]),
            [Found::AllowColumns, resent(1049), resent(3), resent(9001)]
        );
        // Los que no caben en un modo no los conoce nadie.
        assert_eq!(
            scan_all(&[b"\x1b[?00", b"40;65576;7", b"h"]),
            [Found::AllowColumns, resent(7)]
        );
        for bytes in [
            &b"\x1b[?40l"[..],
            b"\x1b[40h",
            b"\x1b[?40:1h",
            b"\x1b[?40$p",
            b"\x1b[?40r",
            b"\x1b[?65576h",
            b"\x1b[?40\x18h",
        ] {
            assert!(scan_all(&[bytes]).is_empty(), "{bytes:?}");
        }
        assert!(Found::AllowColumns.updates_numbering_before());
    }

    /// Lo que queda de los modos 40, 2026, 2027 y 1049 en una terminal de la
    /// biblioteca, reiniciada, a la que se le da `bytes`, y lo que dice el
    /// lector que queda. En la biblioteca, `ESC c` los apaga todos.
    fn library_and_scanner(terminal: &TerminalHandle, bytes: &[u8]) -> ([bool; 4], [bool; 4]) {
        const MODES: [u16; 4] = [40, SYNC_OUTPUT, GRAPHEME_CLUSTER, 1049];
        // Un CAN acaba lo que dejó a medias la vez anterior.
        let bytes = &[b"\x18\x1bc", bytes].concat();
        // SAFETY: la terminal está viva y los bytes valen durante la llamada.
        unsafe { ffi::ghostty_terminal_vt_write(terminal.raw(), bytes.as_ptr(), bytes.len()) };
        let library = MODES.map(|mode| {
            let mut config = ffi::ModeConfig {
                mode: ffi::dec_mode(mode),
                value: false,
            };
            // SAFETY: la terminal está viva; la estructura es del tipo que
            // dice la cabecera.
            let code = unsafe {
                ffi::ghostty_terminal_get(
                    terminal.raw(),
                    ffi::DATA_MODE,
                    std::ptr::from_mut(&mut config).cast(),
                )
            };
            assert_eq!(code, ffi::SUCCESS);
            config.value
        });
        let mut scanner = [false; 4];
        for found in scan_all(&[bytes]) {
            let (mode, set) = match found {
                Found::FullReset => {
                    scanner = [false; 4];
                    continue;
                }
                Found::AllowColumns => (40, true),
                Found::ResentMode { mode } => (mode, true),
                Found::DecMode { mode, set } => (mode, set),
                _ => continue,
            };
            if let Some(index) = MODES.iter().position(|known| *known == mode) {
                scanner[index] = set;
            }
        }
        (library, scanner)
    }

    /// El lector entiende los bytes como la biblioteca, también los de 0x80 a
    /// 0x9F dentro de una secuencia: si se separan, el backend corta donde no
    /// es, da por hecho un reinicio que no hubo o se le escapa un modo. Cada
    /// byte detrás de cada estado, y después cadenas al azar.
    #[test]
    fn el_lector_entiende_los_bytes_como_la_biblioteca() {
        let terminal = TerminalHandle::new(10, 3).unwrap();
        let check = |bytes: &[u8]| {
            let (mut library, scanner) = library_and_scanner(&terminal, bytes);
            // El lector no avisa de que se apague el modo 40, porque el
            // backend no deja que se encienda.
            if bytes.contains(&b'l') {
                library[0] |= scanner[0];
            }
            assert_eq!(library, scanner, "{}", bytes.escape_ascii());
            library.contains(&true)
        };
        for start in [
            &b""[..],
            b"\x1b",
            b"\x1b ",
            b"\x1b[",
            b"\x1b[?",
            b"\x1b[?2026",
            b"\x1b[ ",
            b"\x1b[1?",
            b"\x1b]",
            b"\x1b]2;t",
            b"\x1bP",
            b"\x1bP?",
            b"\x1bP1;",
            b"\x1bP ",
            b"\x1bP??",
            b"\x1bP1:",
            b"\x1bP 1",
            b"\x1bPq",
            b"\x1b_x",
            b"\x1bXx",
            b"\x1b^x",
        ] {
            // De los que no son ASCII ni C1 bastan unos pocos.
            for byte in (0..=0xa0).chain([0xc3, 0xe2, 0xf0, 0xff]) {
                // Lo que sigue sirve de sonda: cada final cuenta solo si el
                // byte dejó el estado al que le toca.
                for end in [
                    &b"[?2027h"[..],
                    b"?2027h",
                    b"2027h",
                    b"h",
                    b"\x9b?2027h",
                    b"\x07\x9b?2027h",
                ] {
                    check(&[b"\x1b[?1049h", start, &[byte], end].concat());
                }
                check(&[b"\x1b[?1049h", start, &[byte], b"c"].concat());
            }
        }

        // Los parámetros que caben en una secuencia.
        for count in 20..28 {
            let params = "7;".repeat(count);
            assert_eq!(
                check(format!("\x1b[?{params}40h").as_bytes()),
                count < 24,
                "{count}"
            );
        }

        // Los principios y los finales de las secuencias que se comparan van
        // enteros, para que lleguen a menudo; el resto son trozos que las
        // cortan o las estropean.
        let pieces: [&[u8]; 40] = [
            b"\x1b[?",
            b"\x1b[?",
            b"\x1b[?",
            b"\x1b[?",
            b"\x9b?",
            b"\x9b?",
            b"40h",
            b"2026h",
            b"2026l",
            b"2027h",
            b"1049h",
            b"1049;40h",
            b"40",
            b"2027;",
            b"h",
            b"l",
            b"\x1b",
            b"\x1b",
            b"c",
            b"\x1bc",
            b"[",
            b"?",
            b";",
            b":",
            b" ",
            b"$",
            b">",
            b"P",
            b"]",
            b"_",
            b"\\",
            b"\x07",
            b"\x18",
            b"\n",
            b"\x7f",
            b"\x80",
            b"\x90",
            b"\x9c",
            b"\x9d",
            b"\xc3",
        ];
        // xorshift64, para no depender de `tg-testkit` aquí (ver
        // `tests/backend/main.rs`).
        let mut state = 0x9E37_79B9_7F4A_7C15_u64;
        let mut next = |bound: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            usize::try_from(state % 1_000_003).unwrap() % bound
        };
        let mut with_modes = 0;
        for _ in 0..8_000 {
            let bytes: Vec<u8> = (0..1 + next(14))
                .flat_map(|_| pieces[next(pieces.len())])
                .copied()
                .collect();
            with_modes += usize::from(check(&bytes));
        }
        assert!(with_modes > 500, "{with_modes}");
    }
}
