use std::path::Path;

use super::*;
use crate::testing::{changes, files, tree};
use crate::{Side, Step};

/// Una revisión con una ronda mandada, compuesta con esa foto.
fn sent_with(photo: u32) -> Review {
    let mut review = Review::default();
    let shown = changes(1, photo, &files([]), &files([("a", "a\n")]));
    review
        .add(&shown, Path::new("a"), Side::After, 1..=1, "no")
        .unwrap();
    let batch = review.compose(&tree(photo), "", |_, _| None).unwrap();
    review.start(&batch).unwrap();
    review.step(batch.round(), Step::Pasted).unwrap();
    review
}

#[test]
fn con_que_se_puede_comparar() {
    let mut review = sent_with(7);
    let (head, start) = (tree(1), tree(2));
    let known = TaskStart::Known(start.clone());
    let scopes = |review: &Review, start: &TaskStart| {
        let found = review.comparisons(&head, start);
        let all = found.all.into_iter().map(|one| (one.scope, one.from));
        (all.collect::<Vec<_>>(), found.is_start_unknown)
    };
    // Un lote pegado y sin mandar todavía no cuenta como una ronda.
    let (task, unsaved) = ((Scope::Task, start), (Scope::Unsaved, head.clone()));
    for (from, all, is_unknown) in [
        (&known, vec![task.clone(), unsaved.clone()], false),
        (&TaskStart::Unknown, vec![unsaved.clone()], true),
        (&TaskStart::Shared, vec![unsaved.clone()], false),
    ] {
        assert_eq!(scopes(&review, from), (all, is_unknown));
    }
    review.step(1, Step::Working).unwrap();
    let sent = (Scope::SinceSent, tree(7));
    let expected = vec![task, unsaved.clone(), sent.clone()];
    assert_eq!(scopes(&review, &known), (expected, false));
    assert_eq!(
        scopes(&review, &TaskStart::Shared),
        (vec![unsaved, sent], false)
    );
}

#[test]
fn que_falta_por_guardar() {
    let difference = |path: &str, kind| Difference {
        path: path.into(),
        kind,
    };
    let renamed = |from: &str| DifferenceKind::Renamed { from: from.into() };
    let task = [
        difference("guardado.rs", DifferenceKind::Modified),
        difference("a medias.rs", DifferenceKind::Modified),
        difference("nombre nuevo.rs", renamed("nombre.rs")),
        difference("otro nuevo.rs", renamed("otro.rs")),
        difference("borrado.rs", DifferenceKind::Deleted),
        difference("nuevo.rs", DifferenceKind::Added),
    ];
    let changes = ChangeSet::list(tree(1), tree(3), &task, Vec::new());
    assert_eq!(changes.unsaved(&[]), Unsaved::default());

    let unsaved = changes.unsaved(&[
        difference("a medias.rs", DifferenceKind::Modified),
        // El cambio de nombre está en un commit, y lo de dentro no; o todo falta, en dos partes.
        difference("nombre nuevo.rs", DifferenceKind::Modified),
        difference("otro.rs", DifferenceKind::Deleted),
        // Lo borrado es, para git, uno que ha cambiado de nombre desde el commit.
        difference("nuevo.rs", renamed("borrado.rs")),
        // Ha vuelto a como estaba al principio, y en el commit está cambiado.
        difference("deshecho.rs", DifferenceKind::Modified),
    ]);
    let files = [
        "a medias.rs",
        "borrado.rs",
        "nombre nuevo.rs",
        "nuevo.rs",
        "otro nuevo.rs",
    ];
    assert_eq!(unsaved.files, files.map(PathBuf::from).into());
    assert_eq!(unsaved.others, [PathBuf::from("deshecho.rs")]);
}
