use super::*;

/// `text` a medio componer en la columna `at` de una fila de `cols`, con el punto de
/// inserción en `caret`. Dice el texto que se ve, sus columnas y la del punto.
fn place(text: &str, caret: usize, at: u16, cols: u16) -> (String, Range<u16>, u16) {
    let text = text.to_owned();
    let placed = Composition { text, caret }.place(at, cols);
    assert_eq!(placed.row.cells.len(), placed.cols.len());
    assert!(placed.cols.end <= cols, "{placed:?}");
    assert!(placed.cols.contains(&placed.caret) || placed.caret == placed.cols.end);
    let shown = placed.row.cells.iter().filter_map(|cell| {
        let ch = (cell.width != CellWidth::SpacerTail).then(|| cell.ch.to_string());
        placed.row.grapheme_of(cell).map(str::to_owned).or(ch)
    });
    (shown.collect(), placed.cols, placed.caret)
}

#[test]
fn va_donde_esta_el_cursor() {
    assert_eq!(place("´", 1, 5, 20), ("´".into(), 5..6, 6));
    // Un ideograma ocupa dos columnas.
    assert_eq!(place("かん", 2, 5, 20), ("かん".into(), 5..9, 9));
    assert_eq!(place("かん", 1, 5, 20), ("かん".into(), 5..9, 7));
    assert_eq!(place("かん", 0, 5, 20), ("かん".into(), 5..9, 5));
    // Un punto que se pasa es el final.
    assert_eq!(place("かん", 9, 5, 20), ("かん".into(), 5..9, 9));
    let composition = Composition::new("かん", Some(9)).unwrap();
    assert_eq!(composition.caret, 2);
    // Un carácter de fuera del plano básico son dos unidades de UTF-16.
    assert_eq!(place("𠮷a", 2, 0, 20), ("𠮷a".into(), 0..3, 2));
    assert_eq!(place("𠮷a", 3, 0, 20), ("𠮷a".into(), 0..3, 3));
}

#[test]
fn si_no_cabe_detras_del_cursor_se_corre() {
    assert_eq!(place("かん", 2, 16, 20), ("かん".into(), 16..20, 20));
    assert_eq!(place("かん", 2, 17, 20), ("かん".into(), 16..20, 20));
    assert_eq!(place("かん", 0, 19, 20), ("かん".into(), 16..20, 16));
    // El cursor puede estar fuera, mientras no llega la pantalla del tamaño nuevo.
    assert_eq!(place("か", 1, 90, 20), ("か".into(), 18..20, 20));
}

#[test]
fn si_no_cabe_en_la_fila_se_ve_lo_de_alrededor_del_punto() {
    assert_eq!(place("abcdefgh", 8, 3, 6), ("cdefgh".into(), 0..6, 6));
    assert_eq!(place("abcdefgh", 7, 3, 6), ("bcdefg".into(), 0..6, 6));
    assert_eq!(place("abcdefgh", 2, 3, 6), ("abcdef".into(), 0..6, 2));
    // No se parte un ideograma por la mitad.
    assert_eq!(place("かんじ", 3, 0, 5), ("んじ".into(), 0..4, 4));
    assert_eq!(place("かんじ", 0, 0, 5), ("かん".into(), 0..4, 0));
    assert_eq!(place("か", 1, 0, 1), (String::new(), 0..0, 0));
}

#[test]
fn lo_que_no_ocupa_va_con_lo_de_delante() {
    assert_eq!(place("e\u{301}x", 2, 0, 9), ("e\u{301}x".into(), 0..2, 1));
    // La mitad de un grafema es él entero.
    assert_eq!(place("e\u{301}x", 1, 0, 9).2, 1);
    assert_eq!(place("か\u{3099}", 2, 0, 9), ("か\u{3099}".into(), 0..2, 2));
    // Sin nada delante, ocupa la suya.
    assert_eq!(place("\u{301}a", 2, 0, 9), ("\u{301}a".into(), 0..2, 2));
    // Un carácter de control no se ve.
    assert_eq!(place("a\tb\n", 4, 0, 9), ("ab".into(), 0..2, 2));
    assert_eq!(place("", 0, 4, 9), (String::new(), 4..4, 4));
}

#[test]
fn va_subrayado() {
    let text = "xか".to_owned();
    let row = Composition { text, caret: 0 }.place(0, 9).row;
    let shown = row
        .cells
        .iter()
        .filter(|cell| cell.width != CellWidth::SpacerTail);
    let lines: Vec<Underline> = shown.map(|cell| cell.underline).collect();
    assert_eq!(lines, [Underline::Single, Underline::Single]);
}
