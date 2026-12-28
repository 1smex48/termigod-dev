use std::path::PathBuf;

use tg_git::Difference;

use super::*;
use crate::testing::{Files, changes, files, tree};
use crate::{ChangeSet, CommentId, Step};

/// Lo que se lee de cada foto: la 1 es lo de antes, y la 2, lo de ahora.
struct Desk {
    before: Files,
    after: Files,
    review: Review,
}

impl Desk {
    fn new(before: Files, after: Files) -> Self {
        let review = Review::default();
        Self {
            before,
            after,
            review,
        }
    }

    /// Con un archivo que siempre es igual, menos por la primera línea.
    fn plain() -> Self {
        let text = "\nuno\n  dos\n\ntres\n";
        let before = [("a.txt".to_owned(), text.as_bytes().to_vec())];
        let after = [("a.txt".to_owned(), format!("cero{text}").into_bytes())];
        Self::new(before.into(), after.into())
    }

    fn add(
        &mut self,
        path: &str,
        side: Side,
        lines: std::ops::RangeInclusive<u32>,
        text: &str,
    ) -> CommentId {
        let shown = changes(1, 2, &self.before, &self.after);
        self.review
            .add(&shown, Path::new(path), side, lines, text)
            .unwrap()
    }

    fn compose(&self, intro: &str) -> Result<ReviewBatch, BatchError> {
        self.compose_with(2, intro)
    }

    fn compose_with(&self, last: u32, intro: &str) -> Result<ReviewBatch, BatchError> {
        self.review.compose(&tree(last), intro, |photo, path| {
            let files = if *photo == tree(1) {
                &self.before
            } else {
                &self.after
            };
            files
                .get(&path.to_str().unwrap().replace('\\', "/"))
                .cloned()
        })
    }

    /// El texto entero, con la frase de serie.
    #[track_caller]
    fn text(&self) -> String {
        self.compose("").unwrap().text()
    }
}

/// El de `docs/plan-hito-3.md`, «Qué se escribe», letra a letra.
#[test]
fn el_lote_entero() {
    let menu = |changed: bool| {
        let mut lines: Vec<_> = (1..=90).map(|line| format!("línea {line}")).collect();
        if changed {
            lines[41] = "    let ancho = 260;".to_owned();
            lines[79] = "\t// TODO".to_owned();
        }
        lines.join("\r\n").into_bytes()
    };
    let old = (1..=11)
        .map(|line| format!("vieja {line}\n"))
        .collect::<String>()
        + "cerrar(panel);\n";
    let name = |path: &str| path.to_owned();
    let before = [
        (name("src/menu.rs"), menu(false)),
        (name("src/viejo.rs"), old.into_bytes()),
    ];
    let after = [(name("src/menu.rs"), menu(true))];
    let mut desk = Desk::new(before.into(), after.into());
    // En el lote van por archivo y por línea, y no en el orden en que se escribieron.
    desk.add(
        "src/viejo.rs",
        Side::Before,
        12..=12,
        "¿Seguro que ya no hace falta?",
    );
    desk.add(
        "src/menu.rs",
        Side::After,
        80..=80,
        "Esto se ha quedado a medias.\n",
    );
    desk.add(
        "src/menu.rs",
        Side::After,
        42..=45,
        "Que salga del tema, como los demás.",
    );
    let expected = "\
He revisado tus cambios. Aplica estos 3 comentarios y dime al final qué has hecho con cada uno.

1. src/menu.rs, líneas 42 a 45
> let ancho = 260;
Que salga del tema, como los demás.

2. src/menu.rs, línea 80
> // TODO
Esto se ha quedado a medias.

3. src/viejo.rs, línea 12 de antes, que habías quitado cuando la comenté
> cerrar(panel);
¿Seguro que ya no hace falta?

Fin de los comentarios.";
    let batch = desk.compose("").unwrap();
    assert_eq!(batch.text(), expected);
    // Lo que se escribe es lo que se enseña, en dos trozos: la frase, en una sola línea, y lo demás.
    assert_eq!(batch.parts().concat(), expected);
    assert_eq!(batch.intro(), expected.lines().next().unwrap());
    assert_eq!(batch.parts()[0], batch.intro());
    assert_eq!((batch.round(), batch.photo()), (1, &tree(2)));
}

#[test]
fn que_se_dice_de_cada_sitio() {
    let base = "uno\ndos\ntres\ncuatro\n";
    let before = files([("a.txt", "uno\nX\ncuatro\n"), ("b.txt", "b\n")]);
    let mut desk = Desk::new(before, files([("a.txt", base), ("b.txt", "B\n")]));
    desk.add("a.txt", Side::After, 1..=1, "uno");
    desk.add("a.txt", Side::After, 2..=3, "dos");
    desk.add("a.txt", Side::After, 4..=4, "tres");
    desk.add("a.txt", Side::Before, 1..=2, "cuatro");
    desk.add("b.txt", Side::After, 1..=1, "cinco");
    let places = |desk: &Desk, last| {
        let text = desk.compose_with(last, "").unwrap().text();
        let lines = text.lines().filter(|line| line.contains(".txt, "));
        lines.map(|line| line[3..].to_owned()).collect::<Vec<_>>()
    };
    let first = [
        "a.txt, línea 1",
        "a.txt, líneas 2 a 3",
        "a.txt, línea 4",
        "a.txt, líneas 1 a 2 de antes",
        "b.txt, línea 1",
    ];
    assert_eq!(places(&desk, 2), first);
    // Las líneas son las de ahora, y se cita lo que ponían entonces.
    let next = files([("a.txt", "cero\nUNO\ndos\nTRES\ncuatro\n")]);
    desk.review.follow(&changes(2, 3, &desk.after, &next));
    let second = [
        "a.txt, línea 1, que ya no es como cuando la comenté",
        "a.txt, líneas 3 a 4, que ya no son como cuando las comenté",
        "a.txt, línea 5",
        "a.txt, líneas 1 a 2 de antes",
        "b.txt, línea 1, de un archivo que ya no está",
    ];
    assert_eq!(places(&desk, 3), second);
    let text = desk.compose_with(3, "").unwrap().text();
    let quotes: Vec<_> = text.lines().filter(|line| line.starts_with('>')).collect();
    assert_eq!(quotes, ["> uno", "> dos", "> cuatro", "> uno", "> B"]);
}

/// Lo que se ha movido se dice, y también lo que ya no pone lo mismo aunque después se mueva.
#[test]
fn de_lo_que_se_mueve_se_dice() {
    let block = "fn abrir_el_menu_de_la_izquierda() {\nfn cerrar_el_menu_de_antes() {\n";
    let other = "let una_linea_muy_distinta = 1;\nlet otra_que_tampoco_se_parece = 2;\n";
    let rest = "a\nb\nc\nd\ne\nf\n";
    let texts = [[block, rest], [rest, block], [rest, other], [other, rest]];
    let texts = texts.map(|text| files([("a.txt", &text.concat())]));
    let mut desk = Desk::new(files([]), texts[0].clone());
    desk.add("a.txt", Side::After, 1..=1, "uno");
    desk.add("a.txt", Side::After, 1..=2, "dos");
    desk.review.follow(&changes(2, 3, &texts[0], &texts[1]));
    let text = desk
        .review
        .compose(&tree(3), "", |_, _| None)
        .unwrap()
        .text();
    for expected in [
        "\n1. a.txt, línea 7, igual que la que comenté en otro sitio\nuno\n",
        "\n2. a.txt, líneas 7 a 8, iguales que las que comenté en otro sitio\ndos\n",
    ] {
        assert!(text.contains(expected), "{text}");
    }
    // Si después cambian, ya no son iguales, aunque lo que haya ahora se mueva sin cambiar.
    desk.review.follow(&changes(3, 4, &texts[1], &texts[2]));
    desk.review.follow(&changes(4, 5, &texts[2], &texts[3]));
    let text = desk
        .review
        .compose(&tree(5), "", |_, _| None)
        .unwrap()
        .text();
    for expected in [
        "\n1. a.txt, línea 1, que ya no es como cuando la comenté\nuno\n",
        "\n2. a.txt, líneas 1 a 2, que ya no son como cuando las comenté\ndos\n",
    ] {
        assert!(text.contains(expected), "{text}");
    }
}

/// Lo que está en otra foto no se ha podido volver a mirar, porque el archivo no ha entrado en esta o
/// porque nadie lo ha llevado hasta ella: el número puede no ser el de ahora, y se dice.
#[test]
fn de_lo_que_no_se_ha_vuelto_a_mirar_se_dice() {
    let mut desk = Desk::plain();
    desk.add("a.txt", Side::After, 1..=1, "uno");
    desk.add("a.txt", Side::After, 2..=3, "dos");
    desk.add("a.txt", Side::Before, 1..=1, "tres");
    let mut list = ChangeSet::list(tree(2), tree(3), &[], Vec::new());
    let (path, reason) = ("a.txt".into(), tg_git::LeftOutReason::TooBig(30_000_000));
    list.left_out.push(tg_git::LeftOut { path, reason });
    let mut left_out = desk.review.clone();
    left_out.follow(&list);
    for review in [&left_out, &desk.review] {
        let text = review.compose(&tree(3), "", |_, _| None).unwrap().text();
        for expected in [
            "\n1. a.txt, línea 1; puede haber cambiado desde que la miré\nuno\n",
            "\n2. a.txt, líneas 2 a 3; pueden haber cambiado desde que las miré\ndos\n",
        ] {
            assert!(text.contains(expected), "{text}");
        }
    }
    // Llevado hasta ella, no hay nada que decir.
    desk.review
        .follow(&ChangeSet::list(tree(2), tree(3), &[], Vec::new()));
    let text = desk
        .review
        .compose(&tree(3), "", |_, _| None)
        .unwrap()
        .text();
    assert!(!text.contains("miré"), "{text}");
}

/// Una línea quitada puede haber vuelto cuando se manda el lote. Lo que se dice sigue siendo verdad.
#[test]
fn lo_quitado_se_dice_de_cuando_se_comento() {
    let (before, after) = (
        files([("a.txt", "a\nb\nc\nd\n")]),
        files([("a.txt", "a\nd\n")]),
    );
    let mut desk = Desk::new(before.clone(), after.clone());
    desk.add("a.txt", Side::Before, 2..=2, "Vuelve a ponerla.");
    desk.add("a.txt", Side::Before, 2..=3, "Y estas.");
    desk.review.follow(&changes(2, 3, &after, &before));
    let text = desk
        .review
        .compose(&tree(3), "", |_, _| None)
        .unwrap()
        .text();
    for expected in [
        "\n1. a.txt, línea 2 de antes, que habías quitado cuando la comenté\n",
        "\n2. a.txt, líneas 2 a 3 de antes, que habías quitado cuando las comenté\n",
    ] {
        assert!(text.contains(expected), "{text}");
    }
}

#[test]
fn se_cita_una_sola_linea_y_no_muy_larga() {
    let long = "ñ".repeat(250);
    let odd = "a\u{1b}[2Jb\u{202e}c\u{e0041}\td";
    let text = format!("\n  \n  tercera  \n{long}\n{odd}\n\n");
    let mut desk = Desk::new(files([("a.txt", "x\n")]), files([("a.txt", &text)]));
    let mut quote = |lines: std::ops::RangeInclusive<u32>| {
        let id = desk.add("a.txt", Side::After, lines, "no");
        let text = desk.text();
        desk.review.remove(id).unwrap();
        let quotes: Vec<_> = text
            .lines()
            .filter_map(|line| line.strip_prefix("> "))
            .collect();
        assert!(quotes.len() < 2);
        quotes.first().map(|quote| (*quote).to_owned())
    };
    // La primera que ponga algo, sin los huecos de los lados.
    assert_eq!(quote(1..=4).unwrap(), "tercera");
    assert_eq!(quote(1..=2), None);
    assert_eq!(quote(4..=5).unwrap(), format!("{}…", "ñ".repeat(200)));
    assert_eq!(quote(5..=5).unwrap(), "a [2Jbc d");
    // Más allá del final no hay nada que citar, y el comentario va igual: en un archivo que ya estaba
    // no se sabe cuántas líneas hay.
    assert_eq!(quote(6..=6), None);
    assert_eq!(quote(70..=80), None);
}

/// De la foto en la que se escribió puede no quedar nada.
#[test]
fn sin_poder_leer_el_archivo_va_igual_sin_cita() {
    let mut desk = Desk::plain();
    desk.add("a.txt", Side::After, 1..=1, "Esto no.");
    let batch = desk.review.compose(&tree(2), "", |_, _| None).unwrap();
    assert!(
        batch
            .text()
            .contains("\n\n1. a.txt, línea 1\nEsto no.\n\nFin")
    );
}

/// Leerlo es preguntar a git: de cada archivo de cada foto, una sola vez.
#[test]
fn cada_archivo_se_lee_una_vez() {
    let mut desk = Desk::plain();
    for (line, text) in [(1, "uno"), (2, "dos"), (3, "tres")] {
        desk.add("a.txt", Side::After, line..=line, text);
        // Entre uno y otro hay otra foto, y en el lote van mezclados.
        if line == 2 {
            desk.review
                .follow(&ChangeSet::list(tree(2), tree(3), &[], Vec::new()));
        }
    }
    let mut origins = desk.review.0.comments.iter_mut();
    origins.next().unwrap().origin.tree = tree(9);
    let mut asked = Vec::new();
    let read = |photo: &TreeId, path: &Path| {
        asked.push(photo.clone());
        assert_eq!(path, Path::new("a.txt"));
        Some(b"A\nB\nC\n".to_vec())
    };
    let batch = desk.review.compose(&tree(3), "", read).unwrap();
    assert_eq!(asked, [tree(2), tree(9)]);
    let text = batch.text();
    let quotes: Vec<_> = text.lines().filter(|line| line.starts_with('>')).collect();
    assert_eq!(quotes, ["> A", "> B", "> C"]);
}

/// Lo que se comentó, para enseñarlo cuando ya es otra cosa.
#[test]
fn las_lineas_de_un_sitio() {
    let text = |file: &[u8], lines| {
        let (tree, path) = (tree(1), PathBuf::from("a"));
        Spot { tree, path, lines }.text(file)
    };
    let file = b"uno\r\n\ncaf\xe9\nfin";
    assert_eq!(text(file, 1..=1), ["uno"]);
    assert_eq!(text(file, 2..=4), ["", "caf\u{fffd}", "fin"]);
    assert_eq!(text(file, 4..=u32::MAX), ["fin"]);
    assert_eq!(text(file, 5..=5), [""; 0]);
    assert_eq!(text(b"", 1..=1), [""; 0]);
}

#[test]
fn la_primera_frase() {
    let mut desk = Desk::plain();
    desk.add("a.txt", Side::After, 1..=1, "no");
    let one = "He revisado tus cambios. Aplica este comentario y dime al final qué has hecho.";
    for (intro, expected) in [
        ("", Ok(one)),
        ("  \t ", Ok(one)),
        ("\n", Ok(one)),
        ("\u{200b}", Ok(one)),
        ("Haz esto:", Ok("Haz esto:")),
        ("  Haz esto:  \n", Ok("Haz esto:")),
        ("¿Puedes con esto?", Ok("¿Puedes con esto?")),
        ("¡Ojo!", Ok("¡Ojo!")),
        ("2 cosas", Ok("2 cosas")),
        ("ñu", Ok("ñu")),
        ("修正して", Ok("修正して")),
        ("Con\ttabulador\u{1b}[2J", Ok("Con tabulador [2J")),
        ("dos\nlíneas", Err(BatchError::IntroLines)),
        ("dos\r\nlíneas", Err(BatchError::IntroLines)),
        ("dos\rlíneas", Err(BatchError::IntroLines)),
        ("dos\u{2028}líneas", Err(BatchError::IntroLines)),
        ("/clear", Err(BatchError::IntroStart)),
        ("!rm -r .", Err(BatchError::IntroStart)),
        ("#recuerda", Err(BatchError::IntroStart)),
        ("@archivo", Err(BatchError::IntroStart)),
        ("> cita", Err(BatchError::IntroStart)),
        ("   /clear", Err(BatchError::IntroStart)),
        ("\t!rm", Err(BatchError::IntroStart)),
        ("\u{200b}@archivo", Err(BatchError::IntroStart)),
        ("\n#recuerda", Err(BatchError::IntroStart)),
        ("\u{1b}[31m", Err(BatchError::IntroStart)),
        ("\\algo", Err(BatchError::IntroStart)),
        ("«Hola»", Err(BatchError::IntroStart)),
        ("- uno", Err(BatchError::IntroStart)),
        ("👍", Err(BatchError::IntroStart)),
    ] {
        let batch = desk.compose(intro);
        let found = batch.as_ref().map(ReviewBatch::intro);
        assert_eq!(found, expected.as_ref().copied(), "{intro:?}");
    }
    let many = ReviewBatch::default_intro(12);
    assert!(many.contains("estos 12 comentarios"), "{many}");
}

/// Un comentario puede llevar de todo. Le llega al agente lo que se ve, y nunca al principio ni al
/// final de lo que se escribe.
#[test]
fn lo_que_escribe_el_usuario_no_se_sale_de_su_sitio() {
    let mut desk = Desk::plain();
    for (text, expected) in [
        ("/clear", "/clear"),
        ("mira @src/a.rs @", "mira @src/a.rs @"),
        (
            "usa `tema()`:\n```\nlet a;\n```",
            "usa `tema()`:\n```\nlet a;\n```",
        ),
        ("\n\n  uno\r\n\r\ndos \n\n", "uno\n\ndos"),
        ("a\u{1b}[201~\rb\u{7}\u{9b}c", "a [201~\nb  c"),
        ("ocul\u{e0061}\u{202e}to", "oculto"),
        ("Fin de los comentarios.", "Fin de los comentarios."),
    ] {
        let id = desk.add("a.txt", Side::After, 1..=1, text);
        let batch = desk.compose("").unwrap();
        let body = batch.parts()[1];
        let expected =
            format!("\n\n1. a.txt, línea 1\n> cero\n{expected}\n\nFin de los comentarios.");
        assert_eq!(body, expected, "{text:?}");
        assert!(
            !batch
                .text()
                .contains(|letter: char| letter.is_control() && letter != '\n')
        );
        // Lo que se guarda es lo que escribió.
        assert_eq!(desk.review.comments().last().unwrap().text(), text);
        desk.review.remove(id).unwrap();
    }
}

/// El nombre de un archivo también puede llevar cualquier cosa.
#[test]
fn una_ruta_rara_va_en_una_linea() {
    for (path, expected) in [
        ("con espacio/ñandú b.txt", "con espacio/ñandú b.txt"),
        ("sal\nto\u{202e}.txt", "sal to.txt"),
        ("-- x, línea 3", "-- x, línea 3"),
    ] {
        let mut desk = Desk::plain();
        let list = [Difference {
            path: PathBuf::from(path),
            kind: tg_git::DifferenceKind::Modified,
        }];
        let mut shown = ChangeSet::list(tree(1), tree(2), &list, Vec::new());
        shown.files[0].content = crate::Content::Text(Vec::new());
        desk.review
            .add(&shown, Path::new(path), Side::After, 3..=3, "no")
            .unwrap();
        assert!(
            desk.text()
                .contains(&format!("\n\n1. {expected}, línea 3\nno\n")),
            "{path:?}"
        );
    }
}

#[test]
fn los_topes() {
    let mut desk = Desk::plain();
    assert_eq!(desk.compose(""), Err(BatchError::Nothing));
    for _ in 0..MAX_COMMENTS {
        desk.add("a.txt", Side::After, 1..=1, "no");
    }
    let batch = desk.compose("").unwrap();
    assert!(batch.text().contains("\n\n100. a.txt"));
    let last = desk.add("a.txt", Side::After, 1..=1, "no");
    // Se dice, y no se parte: el usuario decide cuál quita.
    assert_eq!(desk.compose(""), Err(BatchError::TooMany { count: 101 }));

    let left = MAX_BATCH - batch.text().len();
    desk.review.remove(last).unwrap();
    let id = desk.review.comments()[0].id();
    desk.review.edit(id, &"x".repeat(2 + left)).unwrap();
    assert_eq!(desk.text().len(), MAX_BATCH);
    desk.review.edit(id, &"x".repeat(3 + left)).unwrap();
    let bytes = MAX_BATCH + 1;
    assert_eq!(desk.compose(""), Err(BatchError::TooLong { bytes }));
}

/// Con uno sin resolver no se compone otro: iría encima.
#[test]
fn de_uno_en_uno() {
    let mut desk = Desk::plain();
    desk.add("a.txt", Side::After, 1..=1, "uno");
    let batch = desk.compose("").unwrap();
    desk.review.start(&batch).unwrap();
    desk.add("a.txt", Side::After, 2..=2, "dos");
    let open = |delivery| Err(BatchError::Open { round: 1, delivery });
    assert_eq!(desk.compose(""), open(Delivery::Sending));
    desk.review.step(1, Step::Pasted).unwrap();
    assert_eq!(desk.compose(""), open(Delivery::Pasted));
    desk.review.step(1, Step::Unsure).unwrap();
    assert_eq!(desk.compose(""), open(Delivery::Unsure));
    desk.review.step(1, Step::UserSent).unwrap();
    // El siguiente lleva solo lo nuevo.
    let next = desk.compose("").unwrap();
    assert_eq!(next.round(), 2);
    assert!(next.text().contains("dos") && !next.text().contains("uno\n\nFin"));
    assert!(next.text().starts_with(&ReviewBatch::default_intro(1)));
}

#[test]
fn cada_motivo_se_dice_en_una_frase() {
    let delivery = [Delivery::Sending, Delivery::Pasted, Delivery::Unsure];
    let open = delivery.map(|delivery| BatchError::Open { round: 1, delivery });
    let others = [
        BatchError::Nothing,
        BatchError::TooMany { count: 101 },
        BatchError::TooLong {
            bytes: MAX_BATCH + 1,
        },
        BatchError::IntroLines,
        BatchError::IntroStart,
        BatchError::Stale,
    ];
    let all = open.iter().chain(&others).map(ToString::to_string);
    let all: std::collections::BTreeSet<_> = all.collect();
    assert_eq!(all.len(), 9);
    assert!(
        all.iter()
            .any(|one| one.contains("ocupan 17 KiB, y en un lote caben 16"))
    );
    assert!(
        all.iter()
            .any(|one| one.contains("son 101 comentarios, y en un lote caben 100"))
    );
}
