use tg_testkit::Rng;

use super::*;
use crate::{Line, LineKind};

/// Un trozo que cambia unas líneas por otras, con una igual delante.
fn hunk(old: &[&[u8]], new: &[&[u8]]) -> Hunk {
    let line = |kind| {
        move |text: &&[u8]| Line {
            kind,
            text: text.to_vec(),
            ends: true,
        }
    };
    let same: &[u8] = b"igual";
    let old = old.iter().map(line(LineKind::Removed));
    let new = new.iter().map(line(LineKind::Added));
    let (before, after) = (old.len() as u32, new.len() as u32);
    let lines = [&same].into_iter().map(line(LineKind::Same));
    Hunk {
        before: 10..11 + before,
        after: 20..21 + after,
        lines: lines.chain(old).chain(new).collect(),
    }
}

/// Las dos líneas, con lo que cambia entre corchetes. `None` si no se marca nada.
fn mark(old: &str, new: &str) -> Option<[String; 2]> {
    let words = hunk(&[old.as_bytes()], &[new.as_bytes()]).words();
    let [change] = &words[..] else {
        assert_eq!(words, []);
        return None;
    };
    assert_eq!((change.before, change.after), (11, 21));
    let mark = |line: &str, ranges: &[Range<usize>]| {
        let mut marked = line.to_owned();
        for range in ranges.iter().rev() {
            marked.insert(range.end, ']');
            marked.insert(range.start, '[');
        }
        marked
    };
    Some([mark(old, &change.removed), mark(new, &change.added)])
}

#[test]
fn se_marcan_las_palabras_que_cambian() {
    for (old, new, marked) in [
        (
            "    let ancho = 260;",
            "    let ancho = tema.ancho;",
            Some(["    let ancho = [260];", "    let ancho = [tema.ancho];"]),
        ),
        (
            "abrir(uno, dos)",
            "abrir(uno)",
            Some(["abrir(uno[, dos])", "abrir(uno)"]),
        ),
        (
            "abrir(uno)",
            "abrir(uno, dos)",
            Some(["abrir(uno)", "abrir(uno[, dos])"]),
        ),
        // Un nombre es una sola palabra, y lo que va con puntos son varias.
        (
            "el_menu_de_antes.abrir()",
            "el_menu_nuevo.abrir()",
            Some(["[el_menu_de_antes].abrir()", "[el_menu_nuevo].abrir()"]),
        ),
        // Dos palabras seguidas son un solo trozo, con su hueco.
        (
            "una frase corta y clara",
            "una frase larga e igual de clara",
            Some([
                "una frase [corta y] clara",
                "una frase [larga e igual de] clara",
            ]),
        ),
        // Los signos van de uno en uno.
        (
            "abrir(uno(dos))",
            "abrir(uno(dos));",
            Some(["abrir(uno(dos))", "abrir(uno(dos))[;]"]),
        ),
        // Solo cambia el hueco.
        (
            "  uno dos",
            "\t uno dos",
            Some(["[  ]uno dos", "[\t ]uno dos"]),
        ),
        // Con tildes y con letras hechas de varios caracteres no se parte ninguna.
        (
            "el menú de la niña 👩\u{200d}👧",
            "el menú de la niña 👩\u{200d}👦",
            Some([
                "el menú de la niña [👩\u{200d}👧]",
                "el menú de la niña [👩\u{200d}👦]",
            ]),
        ),
        (
            "año nin\u{303}a",
            "año nina",
            Some(["año [nin\u{303}a]", "año [nina]"]),
        ),
        // No se parecen en nada, o casi.
        ("let ancho = 260;", "fn cerrar(&mut self) {", None),
        ("}", "{", None),
        // Justo un tercio, y una letra menos.
        (
            "aaa bbbbbb",
            "aaa cccccc",
            Some(["aaa [bbbbbb]", "aaa [cccccc]"]),
        ),
        ("aaa bbbbbb", "aaa ccccccc", None),
        // Los huecos no cuentan para parecerse.
        ("                uno;", "                dos(", None),
        ("", "algo", None),
        // Lo que cambia es cómo acaban, y eso no se ve.
        ("igual\r", "igual", None),
        ("igual", "igual", None),
        ("uno dos\r", "uno tres", Some(["uno [dos]\r", "uno [tres]"])),
    ] {
        let marked = marked.map(|marked| marked.map(str::to_owned));
        assert_eq!(mark(old, new), marked, "{old:?} y {new:?}");
    }
}

#[test]
fn cada_linea_se_compara_con_la_del_mismo_puesto() {
    let old: [&[u8]; 3] = [b"uno = 1", b"dos = 2", b"tres = 3"];
    let new: [&[u8]; 2] = [b"uno = 9", b"dos = 9"];
    let words = hunk(&old, &new).words();
    let lines: Vec<_> = words.iter().map(|one| (one.before, one.after)).collect();
    assert_eq!(lines, [(11, 21), (12, 22)]);
    assert_eq!(words[0].removed.first(), Some(&(6..7)));
    // Solo quitadas o solo nuevas: no hay con qué compararlas.
    assert_eq!(hunk(&old, &[]).words(), []);
    assert_eq!(hunk(&[], &new).words(), []);
}

/// Los números son de la línea leída como la enseña el visor, con el carácter de sustitución.
#[test]
fn lo_que_no_es_utf8_no_descoloca_nada() {
    let words = hunk(&[b"caf\xe9 con leche"], &[b"caf\xe9 con hielo"]).words();
    let line = String::from_utf8_lossy(b"caf\xe9 con hielo").into_owned();
    assert_eq!(&line[words[0].added[0].clone()], "hielo");
}

#[test]
fn hay_un_tope_por_linea_y_otro_por_trozo() {
    let line = |end: &str, length: usize| {
        let start = "palabra ".repeat(length / 8 + 1);
        [&start[..length - end.len()], end].concat().into_bytes()
    };
    for (length, count) in [(MAX_LINE, 1), (MAX_LINE + 1, 0)] {
        let words = hunk(&[&line(" a", length)], &[&line(" b", length)]).words();
        assert_eq!(words.len(), count, "{length}");
    }
    let (old, new) = (line(" a", MAX_LINE), line(" b", MAX_LINE));
    let many = hunk(&[&old[..]; 100], &[&new[..]; 100]).words();
    assert_eq!(many.len(), MAX_HUNK / (2 * MAX_LINE));
}

/// Al azar: lo que no se marca es lo mismo en las dos, y los trozos van en orden y sin partir letras.
#[test]
fn lo_que_queda_sin_marcar_es_igual() {
    let pieces = [
        "uno", "dos", "tres", " ", "  ", "(", ")", "ñ", "é", "👍🏽", ".", "_a", "\t",
    ];
    let mut marked = 0;
    for seed in 0..500 {
        let mut rng = Rng::new(seed);
        let mut line: Vec<_> = (0..12).map(|_| pieces[rng.below(13) as usize]).collect();
        let old = line.concat();
        for _ in 0..1 + rng.below(3) {
            line[rng.below(12) as usize] = pieces[rng.below(13) as usize];
        }
        let new = line.concat();
        for change in hunk(&[old.as_bytes()], &[new.as_bytes()]).words() {
            marked += 1;
            let rest = |line: &str, ranges: &[Range<usize>]| {
                let (mut rest, mut end) = (String::new(), 0);
                for range in ranges {
                    assert!(range.start < range.end, "semilla {seed}");
                    assert!(range.start > end || end == 0, "semilla {seed}");
                    rest.push_str(&line[end..range.start]);
                    end = range.end;
                }
                rest.push_str(&line[end..]);
                rest.retain(|letter| !letter.is_whitespace());
                rest
            };
            assert_eq!(
                rest(&old, &change.removed),
                rest(&new, &change.added),
                "semilla {seed}"
            );
        }
    }
    assert!(marked > 200, "{marked}");
}
