use tg_git::{Difference, DifferenceKind, LeftOut, LeftOutReason};
use tg_testkit::Rng;

use super::*;
use crate::testing::{Files, changes, files, patch, tree, write_patch};
use crate::{ReviewBatch, Trace};

const A: &str = "a.txt";

/// Un archivo de tres líneas en el que la segunda es nueva y se ha quitado la última.
fn shown() -> ChangeSet {
    let before = files([(A, "uno\ntres\ncuatro\n"), ("viejo.txt", "x\ny\n")]);
    let after = files([(A, "uno\ndos\ntres\n")]);
    changes(1, 2, &before, &after)
}

fn add(review: &mut Review, side: Side, lines: RangeInclusive<u32>) -> CommentId {
    review
        .add(&shown(), Path::new(A), side, lines, "un comentario")
        .unwrap()
}

fn compose(review: &Review) -> Result<ReviewBatch, BatchError> {
    review.compose(&tree(2), "", |_, _| None)
}

/// Con un comentario en un lote que se está mandando.
fn sending() -> Review {
    let mut review = Review::default();
    add(&mut review, Side::After, 2..=2);
    let batch = compose(&review).unwrap();
    review.start(&batch).unwrap();
    review
}

fn place(review: &Review, id: CommentId) -> (String, RangeInclusive<u32>, Fate, TreeId) {
    let comment = &review.comments()[review.position(id).unwrap()];
    let Place::Now { at, fate } = comment.place().clone() else {
        panic!("es del lado de antes");
    };
    // En Windows, la ruta va con la barra del sistema.
    let path = at.path.to_str().unwrap().replace('\\', "/");
    (path, at.lines, fate, at.tree)
}

#[test]
fn un_comentario_se_apunta_donde_se_ha_escrito() {
    let mut review = Review::default();
    let spot = |number, path: &str, lines| Spot {
        tree: tree(number),
        path: path.into(),
        lines,
    };
    let now = |lines: RangeInclusive<u32>| {
        let (at, fate) = (spot(2, A, lines), Fate::Same);
        (at.clone(), Place::Now { at, fate })
    };
    let before = |removed, path, lines| (spot(1, path, lines), Place::Before { removed });
    for (path, side, lines, (origin, place)) in [
        (A, Side::After, 2..=3, now(2..=3)),
        (A, Side::Before, 3..=3, before(true, A, 3..=3)),
        // De las dos, solo se ha quitado una.
        (A, Side::Before, 2..=3, before(false, A, 2..=3)),
        (
            "viejo.txt",
            Side::Before,
            1..=2,
            before(true, "viejo.txt", 1..=2),
        ),
        // Una de antes que sigue estando es de ahora, con su número de ahora.
        (A, Side::Before, 2..=2, now(3..=3)),
        // Están las dos, pero con otra entre medias.
        (A, Side::Before, 1..=2, before(false, A, 1..=2)),
    ] {
        let id = review
            .add(&shown(), Path::new(path), side, lines, " hola\n")
            .unwrap();
        let comment = review.comments().last().unwrap();
        assert_eq!((comment.id(), comment.text()), (id, " hola\n"));
        assert_eq!((comment.origin(), comment.place()), (&origin, &place));
        assert_eq!(review.state(comment), CommentState::Draft);
        let is_now = matches!(place, Place::Now { .. });
        assert_eq!(comment.side() == Side::After, is_now);
    }
}

/// En el parche, el archivo se llama como ahora. En lo de antes, como se llamaba.
#[test]
fn una_linea_quitada_es_del_nombre_de_antes() {
    let (before, after) = (files([("viejo", "a\nb\n")]), files([("nuevo", "a\n")]));
    let renames = [("viejo".to_owned(), "nuevo".to_owned())].into();
    let bytes = write_patch(&before, &after, &renames, 3);
    let shown = ChangeSet::read(tree(1), tree(2), &patch(&bytes), Vec::new()).unwrap();
    let mut review = Review::default();
    for (lines, path) in [(2..=2, "viejo"), (1..=1, "nuevo")] {
        review
            .add(&shown, Path::new("nuevo"), Side::Before, lines, "no")
            .unwrap();
        assert_eq!(
            review.comments().last().unwrap().origin().path,
            Path::new(path)
        );
    }
}

#[test]
fn lo_que_no_se_puede_comentar() {
    let mut review = Review::default();
    let mut shown = shown();
    let kinds = [
        ("bin", Content::Binary),
        ("grande", Content::TooBig),
        ("sin leer", Content::Unread),
    ];
    for (path, content) in kinds {
        shown.files.push(FileChange {
            path: path.into(),
            kind: DifferenceKind::Modified,
            mode_before: None,
            mode_after: None,
            content,
        });
    }
    #[expect(clippy::reversed_empty_ranges)]
    let backwards = 3..=2;
    let long = "x".repeat(MAX_TEXT + 1);
    for (path, side, lines, text, why) in [
        (A, Side::After, 1..=1, "", CommentError::Empty),
        (A, Side::After, 1..=1, " \n\t", CommentError::Empty),
        // No se ve nada, así que al agente le llegaría vacío.
        (
            A,
            Side::After,
            1..=1,
            "\u{200b}\u{e0041}",
            CommentError::Empty,
        ),
        (A, Side::After, 1..=1, &long, CommentError::TooLong),
        ("otro.txt", Side::After, 1..=1, "no", CommentError::NotShown),
        ("viejo.txt", Side::After, 1..=1, "no", CommentError::NoLines),
        (A, Side::After, 0..=1, "no", CommentError::NoLines),
        (A, Side::After, backwards, "no", CommentError::NoLines),
        ("bin", Side::After, 1..=1, "no", CommentError::NoLines),
        ("grande", Side::After, 1..=1, "no", CommentError::NoLines),
        ("sin leer", Side::Before, 1..=1, "no", CommentError::NoLines),
    ] {
        let error = review
            .add(&shown, Path::new(path), side, lines, text)
            .unwrap_err();
        assert_eq!(error, why, "{path}, {text:.10}");
        assert!(!error.to_string().is_empty());
    }
    assert_eq!(review, Review::default());
    add(&mut review, Side::After, 1..=1);
    review.edit(CommentId(1), &long[1..]).unwrap();
}

/// De un archivo nuevo, de uno borrado y de uno que pasa a ser de otra clase el parche trae todas las
/// líneas: se sabe cuáles no están.
#[test]
fn una_linea_que_no_esta_no_se_puede_comentar() {
    let before = files([
        ("borrado", "a\nb\n"),
        ("borrado vacío", ""),
        ("cambiado", "a\n"),
    ]);
    let after = files([
        ("nuevo", "a\nb\nc"),
        ("nuevo vacío", ""),
        ("cambiado", "b\n"),
    ]);
    let mut shown = changes(1, 2, &before, &after);
    let retyped = "diff --git a/clase b/clase\ndeleted file mode 100644\n\
        index e2d596c89fd258adc4640108fecaa748263193ec..0000000000000000000000000000000000000000\n\
        --- a/clase\n+++ /dev/null\n@@ -1,2 +0,0 @@\n-a\n-b\n\
        diff --git a/clase b/clase\nnew file mode 120000\n\
        index 0000000000000000000000000000000000000000..e2d596c89fd258adc4640108fecaa748263193ec\n\
        --- /dev/null\n+++ b/clase\n@@ -0,0 +1 @@\n+a\n\\ No newline at end of file\n";
    let retyped = ChangeSet::read(tree(1), tree(2), &patch(retyped.as_bytes()), Vec::new());
    shown.files.extend(retyped.unwrap().files);
    for (path, side, last) in [
        ("nuevo", Side::After, 3),
        ("nuevo vacío", Side::After, 0),
        ("borrado", Side::Before, 2),
        ("borrado vacío", Side::Before, 0),
        ("clase", Side::Before, 2),
        ("clase", Side::After, 1),
    ] {
        let mut review = Review::default();
        let mut add = |lines| review.add(&shown, Path::new(path), side, lines, "no");
        for lines in [last + 1..=last + 1, 1..=last + 1, 500..=600] {
            assert_eq!(add(lines), Err(CommentError::NoLines), "{path}, {side:?}");
        }
        assert_eq!(add(1..=last).is_ok(), last > 0, "{path}, {side:?}");
    }
    // De los demás no se sabe cuántas tienen.
    let path = Path::new("cambiado");
    Review::default()
        .add(&shown, path, Side::After, 5..=5, "no")
        .unwrap();
}

/// Una ruta que no es texto no se puede guardar, y la revisión entera dejaría de guardarse.
fn not_text() -> PathBuf {
    #[cfg(unix)]
    let name: std::ffi::OsString = std::os::unix::ffi::OsStringExt::from_vec(b"caf\xe9".to_vec());
    #[cfg(windows)]
    let name: std::ffi::OsString = std::os::windows::ffi::OsStringExt::from_wide(&[0xd800]);
    name.into()
}

#[test]
fn una_ruta_que_no_es_texto_no_estropea_la_revision() {
    let mut review = Review::default();
    let mut shown = shown();
    shown.files[0].path = not_text();
    let error = review.add(&shown, &not_text(), Side::After, 1..=1, "no");
    assert_eq!(error, Err(CommentError::PathNotText));
    let error = review.set_seen(&shown, &not_text(), true);
    assert_eq!(error, Err(CommentError::PathNotText));

    // Tampoco si el archivo pasa a llamarse así después: se queda con el nombre que tenía.
    let id = add(&mut review, Side::After, 2..=2);
    let from = A.into();
    let list = [Difference {
        path: not_text(),
        kind: DifferenceKind::Renamed { from },
    }];
    review.follow(&ChangeSet::list(tree(2), tree(3), &list, Vec::new()));
    assert_eq!(
        place(&review, id),
        (A.to_owned(), 2..=2, Fate::Gone, tree(3))
    );
    serde_json::to_string(&review).unwrap();
}

#[test]
fn cambiar_y_quitar_un_comentario() {
    let mut review = Review::default();
    let first = add(&mut review, Side::After, 1..=1);
    let second = add(&mut review, Side::After, 2..=2);
    review.edit(second, "otra cosa").unwrap();
    assert_eq!(review.edit(second, " "), Err(CommentError::Empty));
    assert_eq!(review.comments()[1].text(), "otra cosa");
    review.remove(first).unwrap();
    for error in [review.remove(first), review.edit(first, "no")] {
        assert_eq!(error, Err(CommentError::Unknown));
    }
    // El número de uno quitado no se vuelve a dar, ni aunque fuera el último.
    review.remove(second).unwrap();
    assert_eq!(add(&mut review, Side::After, 1..=1).get(), 3);

    // Mientras no se sepa qué ha sido de su lote no se toca, y uno nuevo sí.
    let batch = compose(&review).unwrap();
    review.start(&batch).unwrap();
    let draft = add(&mut review, Side::After, 3..=3);
    let sent = CommentId(3);
    for step in [Step::Pasted, Step::Unsure] {
        assert_eq!(review.edit(sent, "no"), Err(CommentError::NotDraft));
        assert_eq!(review.remove(sent), Err(CommentError::NotDraft));
        review.step(batch.round(), step).unwrap();
    }
    review.edit(draft, "sí").unwrap();
    review.step(batch.round(), Step::UserSent).unwrap();
    // Uno mandado dice lo que se mandó: se quita, y no se cambia.
    assert_eq!(review.edit(sent, "no"), Err(CommentError::NotDraft));
    review.remove(sent).unwrap();
    assert_eq!(review.comments().len(), 1);
}

/// Cada paso, desde cada estado: a dónde lleva, o que no se puede y entonces no cambia nada.
#[test]
fn que_estado_sigue_a_cual() {
    use CommentState::{Draft, Pasted, Sent, Unsure};
    let round = 1;
    let reach: [(&[Step], CommentState); 3] = [
        (&[], CommentState::Sending { round }),
        (&[Step::Pasted], Pasted { round }),
        (&[Step::Unsure], Unsure { round }),
    ];
    let steps = [
        Step::NotWritten,
        Step::Pasted,
        Step::Working,
        Step::Unsure,
        Step::UserSent,
        Step::UserErased,
    ];
    let (pasted, sent, unsure) = (Pasted { round }, Sent { round }, Unsure { round });
    let expected = [
        [
            Some(Draft),
            Some(pasted),
            Some(sent),
            Some(unsure),
            None,
            None,
        ],
        [
            None,
            None,
            Some(sent),
            Some(unsure),
            Some(sent),
            Some(Draft),
        ],
        [None, None, Some(sent), None, Some(sent), Some(Draft)],
    ];
    for ((path, from), expected) in reach.into_iter().zip(expected) {
        let mut start = sending();
        path.iter()
            .for_each(|step| start.step(round, *step).unwrap());
        assert_eq!(start.state(&start.comments()[0]), from);
        for (step, expected) in steps.into_iter().zip(expected) {
            let mut review = start.clone();
            let result = review.step(round, step);
            let Some(expected) = expected else {
                assert!(matches!(result, Err(StepError::NotFrom { step: one, .. }) if one == step));
                assert_eq!(review, start, "{from:?} y {step:?}");
                continue;
            };
            result.unwrap();
            assert_eq!(
                review.state(&review.comments()[0]),
                expected,
                "{from:?} y {step:?}"
            );
            // Solo lo que está sin resolver no deja componer otro.
            let is_open = matches!(expected, Pasted { .. } | Unsure { .. });
            assert_eq!(review.open().is_some(), is_open);
            assert_eq!(review.last_sent().is_some(), expected == sent);
            if !is_open {
                // Un aviso que llega tarde no cambia nada.
                for step in steps {
                    let late = review.clone().step(round, step);
                    assert_eq!(late, Err(StepError::NotOpen { round }));
                    assert!(!late.unwrap_err().to_string().is_empty());
                }
            }
        }
    }
}

/// Un aviso del lote que el usuario borró no puede dar por mandado el siguiente.
#[test]
fn el_numero_de_una_ronda_no_se_repite() {
    let mut review = sending();
    review.step(1, Step::NotWritten).unwrap();
    for round in 2..5 {
        let batch = compose(&review).unwrap();
        assert_eq!(batch.round(), round);
        review.start(&batch).unwrap();
        let late = review.step(round - 1, Step::Working);
        assert_eq!(late, Err(StepError::NotOpen { round: round - 1 }));
        review.step(round, Step::Pasted).unwrap();
        review.step(round, Step::UserErased).unwrap();
    }
}

#[test]
fn cada_ronda_lleva_los_suyos_y_su_foto() {
    let mut review = sending();
    let second = add(&mut review, Side::After, 1..=1);
    assert_eq!(review.last_sent(), None);
    review.step(1, Step::Working).unwrap();
    assert_eq!(review.last_sent(), Some(&tree(2)));
    // La foto de la ronda es la que se enseñó, aunque después haya otra.
    let batch = review.compose(&tree(5), "", |_, _| None).unwrap();
    review.follow(&ChangeSet::list(tree(5), tree(6), &[], Vec::new()));
    review.start(&batch).unwrap();
    assert_eq!(review.trees(), [tree(2), tree(5)].into());
    review.step(2, Step::Working).unwrap();
    assert_eq!(review.last_sent(), Some(&tree(5)));
    // Hacen falta las fotos en las que se escribieron, y la de la última ronda.
    assert_eq!(review.trees(), [tree(2), tree(5)].into());
    let states: Vec<_> = review
        .comments()
        .iter()
        .map(|one| review.state(one))
        .collect();
    let sent = |round| CommentState::Sent { round };
    assert_eq!(states, [sent(1), sent(2)]);
    assert_eq!(review.comments()[1].id(), second);
}

#[test]
fn los_comentarios_siguen_a_su_linea_foto_a_foto() {
    let mut review = Review::default();
    let (one, two) = (
        add(&mut review, Side::After, 2..=2),
        add(&mut review, Side::After, 3..=3),
    );
    let gone = add(&mut review, Side::Before, 3..=3);
    let texts = [
        "uno\ndos\ntres\n",
        "x\nuno\ndos\ntres\n",
        "x\nuno\nDOS\ntres\n",
        "x\nuno\ndos\ntres\n",
        "x\ny\nuno\ndos\ntres\n",
    ];
    let mut found = Vec::new();
    for (number, pair) in (2..).zip(texts.windows(2)) {
        let photo = tree(number + 1);
        assert_eq!(review.behind(&photo), [tree(number)].into());
        let (before, after) = (files([(A, pair[0])]), files([(A, pair[1])]));
        review.follow(&changes(number, number + 1, &before, &after));
        assert_eq!(review.behind(&photo), BTreeSet::new());
        found.push([one, two].map(|id| {
            let (_, lines, fate, tree) = place(&review, id);
            assert_eq!(tree, photo);
            (*lines.start(), fate)
        }));
    }
    let expected = [
        [(3, Fate::Same), (4, Fate::Same)],
        [(3, Fate::Changed), (4, Fate::Same)],
        // Aunque vuelva a poner lo de antes, la marca se queda, y sigue a la línea que hay ahora.
        [(3, Fate::Changed), (4, Fate::Same)],
        [(4, Fate::Changed), (5, Fate::Same)],
    ];
    assert_eq!(found, expected);
    // Lo quitado se queda donde se escribió, y de todos se sabe dónde.
    let origins = review
        .comments()
        .iter()
        .map(|one| (one.origin().tree.clone(), one.origin().lines.clone()));
    let origins: Vec<_> = origins.collect();
    assert_eq!(
        origins,
        [(tree(2), 2..=2), (tree(2), 3..=3), (tree(1), 3..=3)]
    );
    assert_eq!(review.comments()[2].id(), gone);
    assert_eq!(review.trees(), [tree(1), tree(2), tree(6)].into());
}

/// La marca de que se ha movido tampoco se va sola.
#[test]
fn lo_que_se_ha_movido_sigue_marcado() {
    let block = "fn una_funcion_con_nombre_largo() {\n";
    let texts = [
        [block, "a\nb\nc\n"],
        ["a\nb\nc\n", block],
        ["a\nb\nc\n", block],
        [block, "a\nb\nc\n"],
    ];
    let texts = texts.map(|text| files([(A, &text.concat())]));
    let mut review = Review::default();
    let shown = changes(1, 2, &files([]), &texts[0]);
    let id = review
        .add(&shown, Path::new(A), Side::After, 1..=1, "no")
        .unwrap();
    for (number, line) in (2..).zip([4, 4, 1]) {
        let index = number as usize - 2;
        review.follow(&changes(
            number,
            number + 1,
            &texts[index],
            &texts[index + 1],
        ));
        let expected = (A.to_owned(), line..=line, Fate::Moved, tree(number + 1));
        assert_eq!(place(&review, id), expected);
    }
}

/// De otra foto que no es la suya, un comentario no se mueve: se quedaría en una línea cualquiera.
#[test]
fn un_parche_de_otra_foto_no_mueve_nada() {
    let mut review = Review::default();
    let id = add(&mut review, Side::After, 2..=2);
    let (before, after) = (files([(A, "a\n")]), files([(A, "b\nc\nd\n")]));
    let old = review.clone();
    review.follow(&changes(1, 3, &before, &after));
    assert_eq!(review, old);
    assert_eq!(place(&review, id).3, tree(2));
}

#[test]
fn si_cambia_el_archivo_el_comentario_va_con_el() {
    let start = files([(A, "uno\ndos\ntres\n")]);
    let step =
        |review: &mut Review, number, before: &Files, after: &Files, renames: &[(&str, &str)]| {
            let renames = renames
                .iter()
                .map(|(from, to)| ((*from).to_owned(), (*to).to_owned()));
            let bytes = write_patch(before, after, &renames.collect(), 3);
            let (from, to) = (tree(number), tree(number + 1));
            review.follow(&ChangeSet::read(from, to, &patch(&bytes), Vec::new()).unwrap());
        };
    let mut review = Review::default();
    let id = add(&mut review, Side::After, 3..=3);
    let moved = files([("b/c.txt", "x\nuno\ndos\ntres\n")]);
    step(&mut review, 2, &start, &moved, &[(A, "b/c.txt")]);
    assert_eq!(
        place(&review, id),
        ("b/c.txt".to_owned(), 4..=4, Fate::Same, tree(3))
    );
    // Lo borran, no vuelve, y vuelve más corto.
    step(&mut review, 3, &moved, &files([]), &[]);
    assert_eq!(
        place(&review, id),
        ("b/c.txt".to_owned(), 4..=4, Fate::Gone, tree(4))
    );
    step(&mut review, 4, &files([]), &files([("otro", "a\n")]), &[]);
    assert_eq!(
        place(&review, id),
        ("b/c.txt".to_owned(), 4..=4, Fate::Gone, tree(5))
    );
    // Si vuelve vacío no tiene ni la primera, y un 0 no se podría volver a leer del disco.
    let mut empty = review.clone();
    step(&mut empty, 5, &files([]), &files([("b/c.txt", "")]), &[]);
    assert_eq!(place(&empty, id).1, 1..=1);
    // Sin leerlo no se sabe cuántas tiene: se queda en la suya.
    let list = [Difference {
        path: "b/c.txt".into(),
        kind: DifferenceKind::Added,
    }];
    let mut unread = review.clone();
    unread.follow(&ChangeSet::list(tree(5), tree(6), &list, Vec::new()));
    assert_eq!(
        place(&unread, id),
        ("b/c.txt".to_owned(), 4..=4, Fate::Changed, tree(6))
    );
    step(
        &mut review,
        5,
        &files([]),
        &files([("b/c.txt", "uno\ndos\n")]),
        &[],
    );
    assert_eq!(
        place(&review, id),
        ("b/c.txt".to_owned(), 2..=2, Fate::Changed, tree(6))
    );
}

/// Un archivo que otro programa tiene abierto no entra en la foto, y en el árbol sale como estaba, o
/// no sale. No es que haya cambiado ni que lo hayan borrado: sus comentarios esperan a la siguiente.
#[test]
fn lo_que_no_entra_en_una_foto_espera_a_la_siguiente() {
    let mut review = Review::default();
    let id = add(&mut review, Side::After, 2..=2);
    review.set_seen(&shown(), Path::new(A), true).unwrap();
    let first = files([(A, "uno\ndos\ntres\n")]);
    let left_out = |path: &str| {
        let (path, reason) = (path.into(), LeftOutReason::Unreadable);
        vec![LeftOut { path, reason }]
    };
    let mut without = changes(2, 3, &first, &files([]));
    without.left_out = left_out(A);
    review.follow(&without);
    assert_eq!(
        place(&review, id),
        (A.to_owned(), 2..=2, Fate::Same, tree(2))
    );
    // Mientras no se sepa cómo está, no está visto. Al volver igual, sí.
    assert!(!review.is_seen(&tree(3), Path::new(A)));
    assert_eq!(review.behind(&tree(4)), [tree(2)].into());
    review.follow(&changes(
        2,
        4,
        &first,
        &files([(A, "uno\ndos\ntres\n"), ("b", "b\n")]),
    ));
    assert_eq!(
        place(&review, id),
        (A.to_owned(), 2..=2, Fate::Same, tree(4))
    );
    assert!(review.is_seen(&tree(4), Path::new(A)));
}

/// Si ya no se puede leer la foto en la que estaban, no se sabe si han cambiado.
#[test]
fn si_falta_una_foto_se_marca_todo_lo_suyo() {
    let mut review = Review::default();
    let id = add(&mut review, Side::After, 2..=2);
    add(&mut review, Side::Before, 3..=3);
    review.set_seen(&shown(), Path::new(A), true).unwrap();
    let old = review.clone();
    review.lose(&tree(1), &tree(3));
    assert_eq!(review, old);
    // Ni siquiera si un archivo borrado sigue sin estar.
    review.follow(&changes(2, 4, &files([(A, "a\n")]), &files([])));
    assert_eq!(place(&review, id).2, Fate::Gone);
    review.lose(&tree(4), &tree(3));
    assert_eq!(
        place(&review, id),
        (A.to_owned(), 2..=2, Fate::Changed, tree(3))
    );
    review = old.clone();
    review.lose(&tree(2), &tree(3));
    assert_eq!(
        place(&review, id),
        (A.to_owned(), 2..=2, Fate::Changed, tree(3))
    );
    assert_eq!(review.comments()[1], old.comments()[1]);
    assert_eq!(review.behind(&tree(3)), BTreeSet::new());
    assert!(!review.is_seen(&tree(3), Path::new(A)));
}

#[test]
fn visto_se_quita_solo_si_el_archivo_cambia() {
    let mut review = Review::default();
    let texts = [("a", "a\n"), ("b", "b\n"), ("c", "c\n"), ("d", "d\n")];
    let first = files(texts);
    let shown = changes(1, 2, &files([]), &first);
    let seen = |review: &Review, photo: u32| {
        let names = ["a", "b", "c", "d", "e"].into_iter();
        let names = names.filter(|name| review.is_seen(&tree(photo), Path::new(name)));
        names.collect::<String>()
    };
    for path in ["a", "b", "c", "d"] {
        review.set_seen(&shown, Path::new(path), true).unwrap();
        // Dos veces es lo mismo que una.
        review.set_seen(&shown, Path::new(path), true).unwrap();
    }
    assert_eq!(review.0.seen.len(), 4);
    assert_eq!(seen(&review, 2), "abcd");
    review.set_seen(&shown, Path::new("d"), false).unwrap();
    assert_eq!(seen(&review, 2), "abc");
    let not_shown = review.set_seen(&shown, Path::new("e"), true);
    assert_eq!(not_shown, Err(CommentError::NotShown));

    // Cambia uno, otro pasa a llamarse de otra forma y el otro sigue igual.
    let second = files([("a", "a\n"), ("b", "B\n"), ("e", "c\n"), ("d", "d\n")]);
    let renames = [("c".to_owned(), "e".to_owned())].into();
    let bytes = write_patch(&first, &second, &renames, 3);
    let next = ChangeSet::read(tree(2), tree(3), &patch(&bytes), Vec::new()).unwrap();
    review.follow(&next);
    assert_eq!(seen(&review, 3), "a");
    // Y aunque vuelva a estar como antes, hay que mirarlo otra vez.
    review.follow(&changes(3, 4, &second, &first));
    assert_eq!(seen(&review, 4), "a");
}

/// Uno borrado también se puede dar por visto, y si vuelve hay que mirarlo.
#[test]
fn uno_borrado_y_visto_deja_de_estarlo_si_vuelve() {
    let mut review = Review::default();
    let gone = Path::new("viejo.txt");
    review.set_seen(&shown(), gone, true).unwrap();
    let (one, two) = (files([(A, "a\n")]), files([(A, "b\n")]));
    review.follow(&changes(2, 3, &one, &two));
    assert!(review.is_seen(&tree(3), gone));
    review.follow(&changes(
        3,
        4,
        &two,
        &files([(A, "b\n"), ("viejo.txt", "x\n")]),
    ));
    assert!(!review.is_seen(&tree(4), gone));
}

/// Quien comenta en lo quitado habla de que se quite. Aunque el trozo esté en otro sitio, el
/// comentario se queda donde se ha puesto.
#[test]
fn un_comentario_en_lo_quitado_no_salta_a_donde_se_ha_movido() {
    let block = "fn una_funcion_con_nombre_largo() {\n";
    let before = files([(A, &format!("{block}a\nb\nc\n"))]);
    let after = files([(A, &format!("a\nb\nc\n{block}"))]);
    let mut review = Review::default();
    let shown = changes(1, 2, &before, &after);
    assert_eq!(shown.trace(Path::new(A), &(1..=1)).fate, Fate::Moved);
    review
        .add(&shown, Path::new(A), Side::Before, 1..=1, "no")
        .unwrap();
    let removed = true;
    assert_eq!(review.comments()[0].place(), &Place::Before { removed });
}

/// Cambie lo que cambie entre la vista previa y el botón, el lote de antes ya no vale.
#[test]
fn un_lote_que_ya_no_es_el_que_se_enseno_no_se_manda() {
    type Edit<'a> = (&'a str, &'a dyn Fn(&mut Review));
    let mut review = Review::default();
    let id = add(&mut review, Side::After, 2..=2);
    let batch = compose(&review).unwrap();
    let edits: [Edit<'_>; 5] = [
        ("otro texto", &|review| review.edit(id, "otro").unwrap()),
        ("uno más", &|review| {
            add(review, Side::After, 1..=1);
        }),
        ("uno menos", &|review| {
            add(review, Side::After, 1..=1);
            review.remove(id).unwrap();
        }),
        ("otra línea", &|review| {
            let (before, after) = (files([(A, "uno\ndos\n")]), files([(A, "x\nuno\ndos\n")]));
            review.follow(&changes(2, 3, &before, &after));
        }),
        ("otra ronda", &|review| {
            let batch = compose(review).unwrap();
            review.start(&batch).unwrap();
            review.step(batch.round(), Step::NotWritten).unwrap();
        }),
    ];
    for (what, edit) in edits {
        let mut review = review.clone();
        edit(&mut review);
        let old = review.clone();
        assert_eq!(review.start(&batch), Err(BatchError::Stale), "{what}");
        assert_eq!(review, old, "{what}");
        let now = compose(&review).unwrap();
        assert_ne!(now.fingerprint(), batch.fingerprint(), "{what}");
    }
    // Sin cambiar nada sale el mismo, con la misma marca.
    let same = compose(&review).unwrap();
    assert_eq!((&same, same.fingerprint()), (&batch, batch.fingerprint()));
    // También si lo único que cambia es la línea que se cita.
    let quoted = review.compose(&tree(2), "", |_, _| Some(b"a\nb\n".to_vec()));
    assert_ne!(quoted.unwrap().fingerprint(), batch.fingerprint());
    // Con otra foto o con otra frase es otro, aunque los comentarios sean los mismos.
    let other = |photo, intro: &str| review.compose(&tree(photo), intro, |_, _| None).unwrap();
    for other in [other(3, ""), other(2, "Haz esto:")] {
        assert_ne!(other.fingerprint(), batch.fingerprint());
    }
    review.start(&same).unwrap();
    let delivery = Delivery::Sending;
    assert_eq!(
        review.start(&same),
        Err(BatchError::Open { round: 1, delivery })
    );
}

/// El texto es del usuario: no sale en un registro ni en un error.
#[test]
fn el_texto_no_sale_en_un_debug() {
    let mut review = Review::default();
    let secret = "SECRETO";
    review
        .add(&shown(), Path::new(A), Side::After, 2..=2, secret)
        .unwrap();
    let read = |_: &TreeId, _: &Path| Some(b"SECRETO\nSECRETO\n".to_vec());
    let batch = review.compose(&tree(2), secret, read).unwrap();
    assert!(batch.text().matches(secret).count() == 3);
    let saved = review.0.clone();
    for shown in [
        format!("{review:?}"),
        format!("{batch:?}"),
        format!("{saved:?}"),
    ] {
        assert!(!shown.contains(secret), "{shown}");
        assert!(shown.contains("bytes"), "{shown}");
    }
}

/// Al azar, con todo a la vez: ningún comentario desaparece si no lo quita el usuario, siempre se
/// puede guardar y leer, y uno de una ronda está como los demás de esa ronda.
#[test]
fn ningun_comentario_se_pierde() {
    let words = ["uno", "dos", "tres", "}", ""];
    let mut sent = 0;
    for seed in 0..150 {
        let mut rng = Rng::new(seed);
        let mut review = Review::default();
        let mut now: Files = files([("a", "uno\ndos\n"), ("b", "}\n}\n")]);
        let mut photo = 1;
        let mut expected = BTreeSet::new();
        for step in 0..40 {
            let at = format!("semilla {seed}, paso {step}");
            let pick = |rng: &mut Rng, count: usize| rng.below(count as u64) as usize;
            match rng.below(6) {
                0 => {
                    let old = now.clone();
                    let name = ["a", "b", "c"][pick(&mut rng, 3)].to_owned();
                    let lines = (0..rng.below(6)).map(|_| words[pick(&mut rng, 5)]);
                    let text = lines.collect::<Vec<_>>().join("\n");
                    if rng.below(5) == 0 {
                        now.remove(&name);
                    } else {
                        now.insert(name, text.into_bytes());
                    }
                    let mut changes = changes(photo, photo + 1, &old, &now);
                    if rng.below(4) == 0 {
                        let (path, reason) = ("a".into(), LeftOutReason::Unreadable);
                        changes.left_out.push(LeftOut { path, reason });
                    }
                    photo += 1;
                    review.follow(&changes);
                    for lost in review.behind(&tree(photo)) {
                        review.lose(&lost, &tree(photo));
                    }
                }
                1 | 2 => {
                    let shown = changes(photo + 1000, photo, &files([]), &now);
                    let name = ["a", "b", "c"][pick(&mut rng, 3)];
                    let line = 1 + rng.below(4) as u32;
                    let added = review.add(&shown, Path::new(name), Side::After, line..=line, "no");
                    expected.extend(added.ok());
                }
                3 => {
                    let Ok(batch) = review.compose(&tree(photo), "", |_, _| None) else {
                        continue;
                    };
                    review.start(&batch).unwrap();
                }
                4 => {
                    let steps = [
                        Step::NotWritten,
                        Step::Pasted,
                        Step::Working,
                        Step::Unsure,
                        Step::UserSent,
                        Step::UserErased,
                    ];
                    let round = review.open().map_or(1, |open| open.round);
                    let done = review.step(round, steps[pick(&mut rng, 6)]);
                    sent += u32::from(done.is_ok() && review.open().is_none());
                }
                _ => {
                    let Some(id) = expected.iter().copied().nth(pick(&mut rng, 8)) else {
                        continue;
                    };
                    if review.remove(id).is_ok() {
                        expected.remove(&id);
                    }
                }
            }
            let found: BTreeSet<_> = review.comments().iter().map(Comment::id).collect();
            assert_eq!(found, expected, "{at}");
            let json = serde_json::to_string(&review).unwrap();
            assert_eq!(
                serde_json::from_str::<Review>(&json).unwrap(),
                review,
                "{at}"
            );
            let open = review.open().map(|open| open.round);
            for comment in review.comments() {
                let state = review.state(comment);
                let is_closed = matches!(state, CommentState::Draft | CommentState::Sent { .. });
                assert_eq!(
                    is_closed,
                    comment.round.is_none() || comment.round != open,
                    "{at}"
                );
            }
        }
    }
    assert!(sent > 100, "{sent}");
}

/// Lo que da `trace` se puede usar también para enseñar en otra comparación algo de antes.
#[test]
fn lo_quitado_se_puede_buscar_en_otra_comparacion() {
    let mut review = Review::default();
    add(&mut review, Side::Before, 3..=3);
    let origin = review.comments()[0].origin().clone();
    let (before, after) = (
        files([(A, "uno\ntres\ncuatro\n")]),
        files([(A, "tres\ncuatro\n")]),
    );
    let trace = changes(1, 9, &before, &after).trace(&origin.path, &origin.lines);
    let (path, lines, fate) = (A.into(), 2..=2, Fate::Same);
    assert_eq!(trace, Trace { path, lines, fate });
}
