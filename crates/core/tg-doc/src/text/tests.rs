use super::*;
use crate::testing::Random;

#[track_caller]
fn decoded(bytes: &[u8]) -> (Shape, String) {
    decode(bytes.to_vec()).unwrap()
}

#[test]
fn lo_que_no_se_toca_vuelve_igual() {
    let cases: [&[u8]; 14] = [
        b"",
        b"\n",
        b"\r\n",
        b"una\ndos\n",
        b"una\r\ndos\r\n",
        b"una\ndos",
        b"una\r\ndos",
        b"una\r\ndos\ntres\r\n",
        b"una\rdos\r",
        b"una\r\r\ndos\r\n",
        b"\xEF\xBB\xBF",
        b"\xEF\xBB\xBFuna\r\n",
        b"\xEF\xBB\xBF\xEF\xBB\xBFuna\n",
        "ñ 日本 😀 e\u{301}\u{2028}\u{85}\n".as_bytes(),
    ];
    for bytes in cases {
        let (shape, text) = decoded(bytes);
        assert_eq!(shape.encode(&text), bytes, "{bytes:?}");
    }
}

#[test]
fn la_marca_no_llega_al_texto() {
    let (shape, text) = decoded(b"\xEF\xBB\xBFuna");
    assert_eq!(text, "una");
    // Y sigue aunque se borre todo.
    assert_eq!(shape.encode(""), b"\xEF\xBB\xBF");
    let (shape, _) = decoded(b"una");
    assert_eq!(shape.encode("dos"), b"dos");
}

#[test]
fn una_linea_nueva_acaba_como_las_demas() {
    // El editor pone siempre `\n` al pulsar Intro, y un pegado trae los suyos.
    let (shape, text) = decoded(b"una\r\ndos\r\n");
    assert_eq!(text, "una\r\ndos\r\n");
    assert_eq!(
        shape.encode("una\r\nnueva\n\ndos\r\n\n"),
        b"una\r\nnueva\r\n\r\ndos\r\n\r\n"
    );
    let (shape, _) = decoded(b"una\ndos\n");
    assert_eq!(shape.encode("una\npegada\r\ndos\n"), b"una\npegada\ndos\n");
}

#[test]
fn si_no_hay_una_sola_forma_de_acabar_no_se_toca_ninguna() {
    // Los dos mezclados, un `\r` suelto y un archivo sin ninguno.
    for bytes in [&b"una\r\ndos\n"[..], b"una\rdos\r\n", b"una\rdos\n", b"una"] {
        let (shape, _) = decoded(bytes);
        let text = "una\nnueva\r\ndos\rtres\n";
        assert_eq!(shape.encode(text), text.as_bytes(), "{bytes:?}");
    }
}

#[test]
fn lo_que_no_es_texto_se_dice() {
    let cases: [(&[u8], NotEditable); 9] = [
        (b"una\0dos", NotEditable::Binary),
        (b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR", NotEditable::Binary),
        // Latin-1, un carácter cortado y uno que UTF-8 no admite.
        (b"a\xF1o", NotEditable::NotUtf8),
        (b"una \xE6\x97", NotEditable::NotUtf8),
        (b"\xED\xA0\x80", NotEditable::NotUtf8),
        // UTF-16 con su marca, en los dos órdenes, aunque lleve ceros.
        (b"\xFF\xFEa\0", NotEditable::NotUtf8),
        (b"\xFE\xFF\0a", NotEditable::NotUtf8),
        // Sin ella no se distingue de un binario.
        (b"a\0b\0", NotEditable::Binary),
        (b"\xEF\xBB\xBF\0", NotEditable::Binary),
    ];
    for (bytes, expected) in cases {
        assert_eq!(decode(bytes.to_vec()).unwrap_err(), expected, "{bytes:?}");
    }
}

#[test]
fn al_azar_lo_que_no_se_toca_vuelve_igual_y_lo_demas_se_puede_volver_a_leer() {
    let mut random = Random(0x5EED);
    for _ in 0..2_000 {
        let before = random.text();
        let (shape, text) = decoded(before.as_bytes());
        assert_eq!(shape.encode(&text), before.as_bytes(), "{before:?}");
        // Con la misma forma, escribir otra vez lo que se escribió no lo cambia.
        let after = random.text();
        let written = shape.encode(&after);
        let read = String::from_utf8(written.clone()).unwrap();
        let read = read
            .strip_prefix('\u{feff}')
            .filter(|_| shape.bom)
            .unwrap_or(&read);
        assert_eq!(shape.encode(read), written, "{before:?} {after:?}");
    }
}
