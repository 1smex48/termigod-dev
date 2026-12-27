//! El texto de `scrollback_text` cuando a la última columna no le cabe un
//! carácter ancho y pasa a la fila siguiente (nota 0004, «Decisiones
//! (2026-12-22), paquete P9, arreglo de la numeración y del texto»), y el de
//! `text` entre dos celdas al azar.

use tg_testkit::Rng;
use tg_vt::{CellPos, CellWidth, Frame, LineRange, TerminalBackend, TextSpan};
use tg_vt_ghostty::GhosttyBackend;

use crate::support::{feed, full, ready, row_text};

/// El texto de las líneas de `start` a `end`, esta sin contar.
fn text(backend: &dyn TerminalBackend, start: u64, end: u64) -> String {
    backend.scrollback_text(LineRange::new(start, end))
}

#[test]
fn una_fila_no_trae_el_caracter_ancho_que_paso_a_la_siguiente() {
    let mut backend = ready(99, 4);
    let line = "a".repeat(98);
    feed(&mut backend, format!("{line}漢字\r\nfin").as_bytes());
    // La última celda es el hueco que dejó el carácter al no caber.
    let frame = full(&mut backend);
    assert_eq!(frame.rows[0].cells[98].width, CellWidth::SpacerHead);
    assert!(frame.rows[0].wrapped);

    assert_eq!(text(&backend, 0, 1), line);
    assert_eq!(text(&backend, 1, 2), "漢字");
    assert_eq!(text(&backend, 2, 3), "fin");
    // Varias filas que empiezan o acaban en ese borde, y todas.
    assert_eq!(text(&backend, 0, 2), format!("{line}漢字"));
    assert_eq!(text(&backend, 1, 3), "漢字\nfin");
    assert_eq!(text(&backend, 0, 3), format!("{line}漢字\nfin"));
}

#[test]
fn el_borde_de_varias_filas_seguidas_y_de_dos_columnas() {
    // A cinco columnas, cada fila lleva dos caracteres anchos y un hueco.
    let mut backend = ready(5, 4);
    feed(&mut backend, "漢字かな漢字".as_bytes());
    for (line, expected) in [(0, "漢字"), (1, "かな"), (2, "漢字")] {
        assert_eq!(text(&backend, line, line + 1), expected);
    }
    assert_eq!(text(&backend, 0, 2), "漢字かな");
    assert_eq!(text(&backend, 0, 3), "漢字かな漢字");
    // A dos, el hueco va detrás de una sola letra.
    let mut backend = ready(2, 4);
    feed(&mut backend, "a漢".as_bytes());
    assert_eq!(text(&backend, 0, 1), "a");
    assert_eq!(text(&backend, 1, 2), "漢");
    assert_eq!(text(&backend, 0, 2), "a漢");
}

#[test]
fn las_filas_del_final_solo_dejan_su_salto_si_hay_algo_escrito() {
    for (bytes, expected) in [
        ("a\r\n\r\n", "a"),
        ("a\r\nb\x1b[2K", "a"),
        // Con espacios escritos se ven igual de vacías, pero cuentan.
        ("a\r\n\r\n  ", "a\n\n"),
        ("a\r\n  \r\n\r\n", "a\n"),
    ] {
        let mut backend = ready(10, 5);
        feed(&mut backend, bytes.as_bytes());
        assert_eq!(text(&backend, 0, 5), expected, "{bytes:?}");
    }
}

/// Trozos de salida con caracteres anchos, juntos y con el cursor de un lado
/// a otro.
const PIECES: [&str; 16] = [
    "a",
    "bc",
    " ",
    "漢",
    "漢字",
    "漢字かな",
    "\r\n",
    "🇪🇸",
    "e\u{301}",
    "\t",
    "abcdefg",
    "\x1b[K",
    "\x1b[X",
    "\x1b[H",
    "\x1b[2;3H",
    "\x1b[9G",
];

/// Un número por debajo de `end`.
fn below(rng: &mut Rng, end: usize) -> usize {
    usize::try_from(rng.below(end as u64)).unwrap()
}

/// Una pantalla de ocho filas con unos cuantos [`PIECES`].
fn scribbled(rng: &mut Rng) -> (GhosttyBackend, u16) {
    let cols = [2, 3, 5, 7, 10][below(rng, 5)];
    let mut backend = ready(cols, 8);
    for _ in 0..1 + rng.below(30) {
        feed(&mut backend, PIECES[below(rng, PIECES.len())].as_bytes());
    }
    (backend, cols)
}

/// Lo que además mueve filas sin moverlas todas, y puede separar las dos
/// mitades de una línea partida.
const REGIONS: [&str; 12] = [
    "\x1b[2;6r",
    "\x1b[3;8r",
    "\x1b[r",
    "\x1b[6;1H\n",
    "\x1b[8;1H\n",
    "\x1b[2;1H\x1bM",
    "\x1b[S",
    "\x1b[L",
    "\x1b[M",
    "\x1b[1K",
    "\x1b[2K",
    "abcdefghijklmnop",
];

/// Una pantalla de ocho filas con unos cuantos [`PIECES`] y [`REGIONS`].
fn scrambled(rng: &mut Rng) -> (GhosttyBackend, u16) {
    let cols = [2, 3, 5, 7, 10][below(rng, 5)];
    let mut backend = ready(cols, 8);
    for _ in 0..1 + rng.below(40) {
        let piece = below(rng, PIECES.len() + REGIONS.len());
        let bytes = PIECES
            .get(piece)
            .unwrap_or_else(|| &REGIONS[piece - PIECES.len()]);
        feed(&mut backend, bytes.as_bytes());
    }
    (backend, cols)
}

fn solid(text: &str) -> String {
    text.split_whitespace().collect()
}

/// Sin los espacios del final de cada línea ni las líneas en blanco del final:
/// en la pantalla no se ve si alguien los escribió.
fn trimmed(text: &str) -> String {
    let lines: Vec<&str> = text.split('\n').map(|line| line.trim_end()).collect();
    lines.join("\n").trim_end_matches('\n').to_owned()
}

/// Lo que se ve entre dos celdas de la pantalla, la primera delante, con las
/// filas partidas juntas. Entra también el carácter que tiene ahí solo su
/// segunda mitad.
///
/// Son los textos que valen, y el primero es el de las filas partidas todas
/// juntas. Una en blanco puede acabar la línea, porque en la pantalla no se ve
/// si son espacios escritos o si se borró. Con `split`, cualquiera: tampoco se
/// ve si la fila de debajo es su otra mitad o ha llegado ahí después.
fn seen_between(frame: &Frame, span: TextSpan, split: bool) -> Vec<String> {
    let mut texts = vec![String::new()];
    for (line, row) in (frame.top_line..).zip(&frame.rows) {
        if line < span.from.line || span.to.line < line {
            continue;
        }
        let mut piece = String::new();
        let mut is_gap = true;
        for (col, cell) in (0..).zip(&row.cells) {
            let pos = CellPos::new(line, col);
            let mut inside = span.from <= pos && pos <= span.to;
            if cell.width == CellWidth::Wide {
                inside |= CellPos::new(line, col + 1) == span.from;
            }
            if inside && matches!(cell.width, CellWidth::Narrow | CellWidth::Wide) {
                is_gap = false;
                match row.grapheme_of(cell) {
                    Some(grapheme) => piece.push_str(grapheme),
                    None => piece.push(cell.ch),
                }
            }
        }
        let joins = row.wrapped && line < span.to.line;
        let is_blank = !is_gap && piece.trim_end().is_empty();
        let ends = !joins || split || is_blank;
        let joined = texts.iter().filter(|_| joins);
        let joined = joined.map(|text| format!("{text}{piece}"));
        let ended = texts.iter().filter(|_| ends);
        let ended = ended.map(|text| format!("{text}{}\n", piece.trim_end()));
        texts = joined.chain(ended).collect();
    }
    texts.iter().map(|text| trimmed(text)).collect()
}

/// Una línea partida que ha perdido una de sus mitades no se junta con la fila
/// que ha quedado en su sitio, ni se lleva los espacios que le sobran.
#[test]
fn media_linea_partida_no_se_junta_con_lo_que_no_es_suyo() {
    let long = "abcdefghijklmnopqrstuvwxyz0123456789";
    let rest = &long[20..];
    for (bytes, expected) in [
        (
            // Un salto de línea al final de una región, como los que mandan
            // tmux o un paginador con cabecera.
            format!("cabecera\r\n{long}\r\nfin\x1b[2;6r\x1b[6;1H\n"),
            format!("cabecera\n{rest}\nfin"),
        ),
        (
            format!("hola\r\n{long}\r\nfin\x1b[2;20H\x1b[1K"),
            format!("hola\n\n{rest}\nfin"),
        ),
        (
            // Y con filas en blanco por medio.
            format!("a\r\n\n\n{long}\r\nfin\x1b[4;6r\x1b[6;1H\n"),
            format!("a\n\n\n{rest}\nfin"),
        ),
        (
            // Al revés: la que se va, por abajo, es la segunda.
            format!("uno\r\n{long}\r\nfin\x1b[1;3r\x1b[H\x1bM"),
            format!("\nuno\n{}\nfin", &long[..20]),
        ),
        (
            // La segunda se va por arriba, y en su sitio se escribe otra.
            format!("{long}\x1b[2;6r\x1b[6;1H\n\x1b[2;1Hotra"),
            format!("{}\notra", &long[..20]),
        ),
        (
            // Lo mismo si la primera acaba en espacios.
            format!("hola{:20}fin\x1b[2;6r\x1b[6;1H\n\x1b[2;1Hotra", ""),
            "hola\notra".to_owned(),
        ),
        (
            // Se ha metido otra línea entre las dos mitades.
            format!("{long}\r\nfin\x1b[2;1H\x1b[Lotra"),
            format!("{}\notra\n{rest}\nfin", &long[..20]),
        ),
        (
            // Dos filas seguidas de la misma línea borradas.
            format!("a{long}{long}\r\nfin\x1b[1;20H\x1b[1K\x1b[2;20H\x1b[1K"),
            format!("\n\n{}\nfin", &long[3..]),
        ),
        (
            // Con un hueco al final de la primera.
            format!("uno\r\n{long}\r\nfin\x1b[2;18H\x1b[3X\x1b[1;3r\x1b[H\x1bM"),
            format!("\nuno\n{}\nfin", &long[..17]),
        ),
    ] {
        for alternate in ["", "\x1b[?1049h"] {
            let mut backend = ready(20, 7);
            feed(&mut backend, format!("{alternate}{bytes}").as_bytes());
            let frame = full(&mut backend);
            let whole = LineRange::new(frame.top_line, frame.lines.last + 1);
            assert_eq!(backend.scrollback_text(whole), expected, "{bytes:?}");
        }
    }
}

#[test]
fn al_azar_entre_dos_celdas_sale_lo_que_se_ve_entre_ellas() {
    al_azar_sale_lo_que_se_ve(scribbled, false);
}

#[test]
fn al_azar_tambien_con_regiones_y_filas_borradas() {
    al_azar_sale_lo_que_se_ve(scrambled, true);
}

fn al_azar_sale_lo_que_se_ve(screen: impl Fn(&mut Rng) -> (GhosttyBackend, u16), split: bool) {
    let (mut wide_edges, mut spacers, mut joined) = (0, 0, 0);
    for seed in 0..1500 {
        let mut rng = Rng::new(seed);
        let (mut backend, cols) = screen(&mut rng);
        let frame = full(&mut backend);
        let mut cell = || {
            let y = below(&mut rng, 8);
            let x = below(&mut rng, usize::from(cols));
            match frame.rows[y].cells[x].width {
                CellWidth::SpacerHead => spacers += 1,
                CellWidth::Wide | CellWidth::SpacerTail => wide_edges += 1,
                CellWidth::Narrow => {}
            }
            CellPos::new(frame.top_line + y as u64, u16::try_from(x).unwrap())
        };
        for _ in 0..8 {
            let span = TextSpan::new(cell(), cell());
            let text = trimmed(&backend.text(span).unwrap());
            let expected = seen_between(&frame, span.ordered(), split);
            assert!(
                expected.contains(&text),
                "semilla {seed}, {cols} columnas, {span:?}: {text:?} no es {expected:?}"
            );
            joined += usize::from(text == expected[0]);
        }
    }
    // Lo normal es que las filas partidas sigan juntas.
    assert!(joined > 11_000, "{joined} de 12.000");
    assert!(wide_edges > 1000, "{wide_edges} mitades");
    assert!(spacers > 100, "{spacers} huecos");
}

#[test]
fn al_azar_cada_fila_da_su_texto_y_los_rangos_seguidos_no_repiten_nada() {
    let mut spacers = 0;
    for seed in 0..1500 {
        let mut rng = Rng::new(seed);
        let (mut backend, cols) = scribbled(&mut rng);
        let frame = full(&mut backend);
        for (y, row) in frame.rows.iter().enumerate() {
            let line = frame.top_line + y as u64;
            assert_eq!(
                text(&backend, line, line + 1),
                row_text(&frame, y),
                "semilla {seed}, {cols} columnas, fila {y}"
            );
            let edge = row.cells.last().unwrap().width == CellWidth::SpacerHead;
            spacers += usize::from(edge);
        }
        // Entre un rango y el siguiente solo pueden faltar espacios y saltos
        // de línea.
        let (first, end) = (frame.lines.first, frame.lines.last + 1);
        let whole = solid(&text(&backend, first, end));
        for cut in first..end {
            assert_eq!(text(&backend, cut, cut), "", "de un rango vacío, nada");
        }
        for cut in first + 1..end {
            let parts = text(&backend, first, cut) + &text(&backend, cut, end);
            assert_eq!(solid(&parts), whole, "semilla {seed}, corte en {cut}");
        }
    }
    assert!(spacers > 100, "{spacers} huecos");
}

/// `CSI 22 J` sube al historial lo que hay en la pantalla, también en la alternativa, que
/// no lo enseña: el texto de sus líneas es el que se ve.
#[test]
fn el_texto_de_la_alternativa_es_el_que_se_ve() {
    let mut backend = ready(20, 5);
    feed(&mut backend, b"principal\r\n\x1b[?1049h\x1b[Huno\r\ndos");
    feed(&mut backend, b"\x1b[22J\x1b[3;1Htres");
    let frame = full(&mut backend);
    for (y, line) in (frame.top_line..=frame.lines.last).enumerate() {
        assert_eq!(text(&backend, line, line + 1), row_text(&frame, y), "{y}");
    }
    assert_eq!(
        text(&backend, frame.top_line + 2, frame.top_line + 3),
        "tres"
    );
}
