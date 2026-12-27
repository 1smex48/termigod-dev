use super::*;
use crate::testing::{cells, link};

const URL: &str = "https://ejemplo.es/a";
const COLS: u16 = 20;

/// Unas filas de 20 columnas. Lo que va entre llaves es un enlace a `URL`, y entre
/// corchetes, a otra dirección.
fn rows(lines: &[&str]) -> Vec<FrameRow> {
    let row = |(y, line): (u16, &&str)| {
        let mut row = FrameRow::blank(y, COLS);
        let (mut col, mut target) = (0, None);
        for ch in line.chars() {
            match ch {
                '{' => target = Some(URL),
                '[' => target = Some("https://otro.es/"),
                '}' | ']' => target = None,
                _ => {
                    let written = cells(&ch.to_string());
                    let cols = col..col + written.len();
                    row.cells[cols.clone()].copy_from_slice(&written);
                    col = cols.end;
                    if let Some(target) = target {
                        link(&mut row, cols, target);
                    }
                }
            }
        }
        row
    };
    (0..).zip(lines).map(row).collect()
}

fn found(lines: &[&str], y: u16, col: u16) -> Option<Vec<(u16, Range<u16>)>> {
    let link = find(&rows(lines), y, col)?;
    assert_eq!(link.address, URL);
    Some(link.cells)
}

#[test]
fn un_enlace_son_sus_celdas_seguidas() {
    let line = &["ver {el manual} y {otro}"];
    for col in 4..13 {
        assert_eq!(found(line, 0, col), Some(vec![(0, 4..13)]), "{col}");
    }
    assert_eq!(found(line, 0, 16), Some(vec![(0, 16..20)]));
    for col in [0, 3, 13, 14] {
        assert_eq!(found(line, 0, col), None, "{col}");
    }
    // Fuera de la pantalla no hay nada.
    assert_eq!(found(line, 0, COLS), None);
    assert_eq!(found(line, 1, 0), None);

    // Dos distintos pegados, y un carácter ancho entero.
    assert_eq!(found(&["{uno}[dos]"], 0, 2), Some(vec![(0, 0..3)]));
    for col in 1..4 {
        assert_eq!(found(&["a{日b}"], 0, col), Some(vec![(0, 1..4)]), "{col}");
    }
}

#[test]
fn un_enlace_partido_en_varias_filas_es_uno() {
    let lines = &[
        "│ ver {un enlace que}│",
        "│ {ocupa tres filas} │",
        "│ {y acaba aqui}, eh │",
        "│ {y este es otro}",
    ];
    let whole = vec![(0, 6..19), (1, 2..18), (2, 2..14)];
    for (y, col) in [(0, 6), (0, 18), (1, 2), (1, 10), (2, 2), (2, 13)] {
        assert_eq!(found(lines, y, col), Some(whole.clone()), "{y} {col}");
    }
    // El de abajo no es suyo: entre los dos hay texto.
    assert_eq!(found(lines, 3, 5), Some(vec![(3, 2..16)]));

    for (lines, y, col, expected) in [
        // Tampoco si la fila sigue detrás de él.
        (&["{uno} y mas", "{dos}"][..], 0, 0, (0, 0..3)),
        (&["{uno} y mas", "{dos}"], 1, 0, (1, 0..3)),
        (&["{uno}", "y mas {dos}"], 0, 0, (0, 0..3)),
        (&["{uno}", "y mas {dos}"], 1, 6, (1, 6..9)),
        // Con otro enlace en medio.
        (&["{uno}", "[dos] {tres}"], 0, 0, (0, 0..3)),
        (&["{uno}", "[dos] {tres}"], 1, 5, (1, 4..8)),
        // Una fila vacía los separa.
        (&["{uno}", "", "{dos}"], 0, 0, (0, 0..3)),
        (&["{uno}", "", "{dos}"], 2, 0, (2, 0..3)),
        // Dos en la misma fila: el de abajo sigue al segundo y no al primero.
        (&["{uno} {dos}", "x {tres}"], 0, 0, (0, 0..3)),
    ] {
        assert_eq!(found(lines, y, col), Some(vec![expected]), "{lines:?} {y}");
    }
    let lines = &["{uno} {dos}", "{tres}"];
    assert_eq!(found(lines, 0, 1), Some(vec![(0, 0..3)]));
    let second = vec![(0, 4..7), (1, 0..4)];
    assert_eq!(found(lines, 0, 5), Some(second.clone()));
    assert_eq!(found(lines, 1, 1), Some(second));
}

#[test]
fn solo_se_abre_lo_que_lleva_a_un_navegador_o_al_correo() {
    for same in [
        "https://ejemplo.es",
        "http://ejemplo.es/a?b=c&d=%20#e",
        "HTTPS://Ejemplo.es/",
        "http://127.0.0.1:3000/",
        "http://[::1]:3000/",
        "http://[::1]/",
        "http://[::ffff:127.0.0.1]:65535/",
        "http://a:b@ejemplo.es:65535/",
        "mailto:a@b.es?subject=hola",
    ] {
        assert_eq!(address(same).as_deref(), Some(same));
    }
    for refused in [
        "file:///C:/Windows/System32/calc.exe",
        "file://servidor/algo.exe",
        "javascript:alert(1)",
        "vscode://file/a",
        "ms-msdt:/id",
        "search-ms:query=a",
        "ftp://ejemplo.es",
        "C:\\Windows\\notepad.exe",
        "\\\\servidor\\algo",
        "ejemplo.es",
        "//ejemplo.es",
        "",
        ":",
        // Sin servidor, Windows podría buscar otra cosa con ese nombre.
        "http:",
        "http:calc.exe",
        "https://",
        "https:///ruta",
        "https://usuario@",
        "https://?a",
        "https://:80/",
        // Con tantos ceros, el puerto taparía el servidor.
        "https://malo.es:000443/",
        "https://malo.es:0000000443/",
        "http://[::1]:0000000443/",
        "mailto:",
        // Ni con un esquema bueno escondido en otro sitio.
        "file://a?https://ejemplo.es",
        " https://ejemplo.es",
        "https://ejemplo.es/a b",
        "https://ejemplo.es/\u{a0}",
        "https://ejemplo.es/\nfile:",
        "https://ejemplo.es/\u{0}",
        "https://bueno.es\\@malo.es/",
    ] {
        assert_eq!(address(refused), None, "{refused:?}");
    }
}

#[test]
fn lo_que_no_es_ascii_va_con_porcentaje() {
    for (target, expected) in [
        ("https://ñu.es/día", "https://%C3%B1u.es/d%C3%ADa"),
        // Una «а» cirílica.
        ("https://b\u{430}nco.es", "https://b%D0%B0nco.es"),
        // La marca que escribe al revés lo que sigue.
        ("https://a.es/\u{202e}gpj", "https://a.es/%E2%80%AEgpj"),
        (
            r#"https://a.es/"--orden|<x>`{y}^"#,
            "https://a.es/%22--orden%7C%3Cx%3E%60%7By%7D%5E",
        ),
    ] {
        assert_eq!(address(target).as_deref(), Some(expected));
    }
}

#[test]
fn el_usuario_no_tapa_el_servidor() {
    // Lo que dice de quién es la dirección va aparte de lo demás, que se puede cortar.
    for (address, place, rest) in [
        ("https://ejemplo.es", "https://ejemplo.es", ""),
        ("https://ejemplo.es/a@b", "https://ejemplo.es", "/a@b"),
        ("https://banco.es@malo.es/", "https://…@malo.es", "/"),
        ("https://a:b@c@malo.es:80?x", "https://…@malo.es:80", "?x"),
        ("https://malo.es?a@b", "https://malo.es", "?a@b"),
        ("https://malo.es#a@b/", "https://malo.es", "#a@b/"),
        ("mailto:a@b.es", "mailto:a@b.es", ""),
        (
            "mailto:a@b.es?body=http://c@d",
            "mailto:a@b.es",
            "?body=http://c@d",
        ),
    ] {
        assert_eq!(label(address), (place.to_owned(), rest), "{address}");
    }
}
